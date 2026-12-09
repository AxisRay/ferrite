//! The RM-08's Bluetooth task (`tasks::bt08`, the `bt-audio` feature, on with radio-rm08 only): the only owner of the module's
//! power (PB9), its control line (PA3), USART1 and the Bluetooth audio route (PE9, PC9 with the speaker, PE4 low
//! while it holds the route). The module's logic is `ferrite_core::rm08bt` (host-tested); stock's behaviour is
//! `~/Code/rm08/analysis/bluetooth.md`.
//!
//! - 0 9 2 1 (`chan::BT_ON`, off in Low Power Mode) powers it: USART1 at 115200 8N1, PB9 and PA3 high; off: USART1
//!   off (its pins analog), PB9 and PA3 low, the route back to the radio. Off at every power-on unless 0 9 2 1 is on.
//! - **Never a transmission.** This task sends nothing to the Radio task. The module's PTT lines (PC8 "PTT 1", PC7
//!   "PTT 2", pulled up) are only read and counted while it is on; PC8 is never driven (stock drives it low after a
//!   transmission: Ferrite has none). A BLE PTT button and an accessory's channel keys are counted the same way.
//! - The terminal's `bt` (builds with the line commands, [`answer`]; `tools/mkbinx.sh bt`) searches, lists,
//!   connects, disconnects and sets the role. Every line to and from the module goes to the cable log (TERM-28) in
//!   builds that have one (the bench builds, which don't fit the RM-08's flash yet).

use crate::chan::BT_ON;
use crate::hal::gpio::{pin, Pin, GPIOC};
use crate::hal::uart;
use crate::report::UART_BT;
use core::cell::RefCell;
use core::sync::atomic::Ordering::Relaxed;
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::blocking_mutex::Mutex;
use embassy_time::{Instant, Timer};
use ferrite_core::rm08bt::{Bt, Dev, Out, Status, BAUD, CMD_MAX, DEVICES};

/// PC8 / PC7: the module's "PTT 1" / "PTT 2" lines, low = pressed (stock 0x08009EDC). Inputs with pull-up, always.
const PTT1: Pin = pin(GPIOC, 8);
const PTT2: Pin = pin(GPIOC, 7);

/// The module as last seen, for the screens and the terminal.
static SEEN: Mutex<CriticalSectionRawMutex, RefCell<(Status, [Dev; DEVICES])>> =
    Mutex::new(RefCell::new((Status::OFF, [Dev::EMPTY; DEVICES])));

/// A request from the terminal's `bt`, for the task's next turn.
#[cfg(feature = "line-cmds")]
static ASK: embassy_sync::signal::Signal<CriticalSectionRawMutex, ferrite_core::rm08bt::Req> = embassy_sync::signal::Signal::new();

/// The module's state now.
pub fn status() -> Status {
    SEEN.lock(|s| s.borrow().0)
}

fn now_ms() -> u32 {
    Instant::now().as_millis() as u32
}

#[embassy_executor::task]
pub async fn task() {
    let mut bt = Bt::new();
    let mut lines = ferrite_core::rm08bt::Lines::new();
    loop {
        let want = BT_ON.load(Relaxed);
        #[cfg(feature = "line-cmds")]
        if let Some(r) = ASK.try_take() {
            let _ = bt.ask(r, now_ms());
        }
        while let Some(b) = uart::getc(UART_BT) {
            if lines.push(b) {
                let l = lines.line();
                log(b"bt: < ", l);
                let o = bt.poll(now_ms(), want, Some(l));
                apply(o).await;
            }
        }
        let o = bt.poll(now_ms(), want, None);
        apply(o).await;
        bt.ptt_lines(!PTT1.read(), !PTT2.read());
        SEEN.lock(|s| {
            let mut s = s.borrow_mut();
            s.0 = *bt.status();
            let d = bt.devices();
            s.1[..d.len()].copy_from_slice(d);
        });
        Timer::after_millis(10).await;
    }
}

async fn apply(o: Out) {
    match o.power {
        Some(true) => {
            // Stock: USART1 already running, PA3 then PB9 high, no wait.
            uart::init(UART_BT, BAUD);
            crate::board::BT_CTL.write(true);
            crate::board::BT_PWR.write(true);
        }
        Some(false) => {
            uart::deinit(UART_BT);
            crate::board::BT_PWR.write(false);
            crate::board::BT_CTL.write(false);
        }
        None => {}
    }
    if let Some(on) = o.route {
        crate::board::bt_route(on);
    }
    if let Some(c) = o.send {
        let mut t = [0u8; CMD_MAX];
        let n = c.text(&mut t);
        log(b"bt: > ", &t[..n - 2]);
        // 115200: about 87 us a byte; each byte as the data register takes it, yielding between.
        for &b in &t[..n] {
            while !uart::tx_free(UART_BT) {
                embassy_futures::yield_now().await;
            }
            uart::write(UART_BT, &[b]);
        }
    }
}

/// TERM-28: the line on the cable log (bench builds; nothing otherwise).
fn log(tag: &[u8], l: &[u8]) {
    crate::bringup::linef(|w| {
        let _ = ufmt::uwrite!(w, "{}{}", core::str::from_utf8(tag).unwrap_or(""), core::str::from_utf8(l).unwrap_or("?"));
    });
}

/// The terminal's `bt` (`DebugReq::Bt08`): line `i` of the answer; at `i` 0 a request is taken (or refused).
#[cfg(feature = "line-cmds")]
pub fn answer(ask: ferrite_core::msg::Bt08Ask, i: u8) -> ferrite_core::msg::DebugAns {
    use ferrite_core::msg::{Bt08Ask, DebugAns};
    use ferrite_core::rm08bt::{refused, status_line};
    let (st, devs) = SEEN.lock(|s| *s.borrow());
    let mut text = [0u8; 48];
    let (list, req) = match ask {
        Bt08Ask::Status => (false, None),
        Bt08Ask::List => (true, None),
        Bt08Ask::Do(r) => (false, Some(r)),
    };
    if let (0, Some(r)) = (i, req) {
        if let Some(why) = refused(&st, r) {
            return DebugAns::Refused(why);
        }
        ASK.signal(r);
        let s = b"  asked; bt shows the module";
        text[..s.len()].copy_from_slice(s);
        return DebugAns::Bt08 { text, n: s.len() as u8, more: false };
    }
    match status_line(&st, &devs[..st.found as usize], list, i, &mut text) {
        Some(n) => DebugAns::Bt08 { text, n: n as u8, more: true },
        None if i == 0 && list => {
            let s = b"  none found: bt search";
            text[..s.len()].copy_from_slice(s);
            DebugAns::Bt08 { text, n: s.len() as u8, more: false }
        }
        None => DebugAns::Bt08 { text, n: 0, more: false },
    }
}
