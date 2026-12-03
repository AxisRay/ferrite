//! The RM-08's link task (in place of the RT-950's `tasks/link.rs`, picked by `tasks/mod.rs`): USB is its cable.
//!
//! - **USB HID, stock's identity** (`at32-usbd`: 2E3C:5745, 64-byte reports with ID 0xF0, the 0xF0 framing and its
//!   CRC-16/XMODEM). A host opens a session with stock's CPS handshake (`PROGRAMC8000U`), answered ACK with the data
//!   `FERRITE`; after it, CONSOLE ('c') reports carry a raw byte stream each way. **That stream is the RM-08's
//!   programming cable**: its bytes go to `TERM_IN` and `TERM_OUT`'s to the host, exactly as the RT-950's link task
//!   moves UART4's, so the UI task's ports run the terminal, the link protocol and KISS on it unchanged (TERM-2's
//!   first-byte switch, the link trusted as the cable is, LINK-7, remote keys `BY_CABLE`), and the cable log
//!   (TERM-28, bench builds) goes there too. What differs from the cable: no rate (`BAUD`'s answer changes
//!   nothing here: the request is taken and dropped), no XON/XOFF (a host report waits NAKed in the endpoint until
//!   there is room, so nothing is lost), no speaker-mic or keyed hold (the RM-08 has neither), and no receive audio
//!   (`ferrite_core::model::LINK_AUDIO`). What the UI writes while no host has handshaken is dropped, as a cable with
//!   nothing on its far end would, so no writer waits for room that never comes, and a host's first report after its
//!   handshake is its own answer.
//! - **Stock's update path**: 'U' after the handshake is answered ACK (stock's reply), then the stock bootloader
//!   ([`to_bootloader`]). Every other stock command gets 0xE3, a damaged report 0xE4, as stock.
//! - **The USB clock**: the 48 MHz HICK trimmed by the ACC against the host's SOF (`at32::clock_hick48_acc`), not
//!   stock's PLL / 2.5: Ferrite's governor moves the PLL between 24, 120 and 240 MHz (through the 8 MHz crystal while
//!   it switches), and no USBDIV makes 48 MHz from 24 or 240. The HICK runs whatever the PLL does; the clock switch
//!   only holds interrupts off for about 0.7 ms, which the endpoints ride out NAKing (the host polls every 2 ms).
//! - **Leaving the bus** (`at32::disconnect`: the block reset and powered down, D+ held low): the fault path, the
//!   power-off ([`usb_off`]) and the bootloader jump.
//! - No mic transmit: UART4 is the hand mic's line (`board::MIC_RX`); the input task only listens on it (HW.md rule 4).
//! - No Bluetooth: the RM-08's module is another one with another command set (~/Code/rm08/FINDINGS.md). It stays
//!   powered down (PB9 low, PA3 low, USART1 off) whatever 0 9 2 1 says; what the UI queues for it is dropped.
//!
//! The USB interrupt (IRQ 20, USB_LP / CAN1_RX0, as stock's vector table has it; priority [`PRIO_USB`], below the three
//! executors) handles the block and moves reports to and from the pipe; this task moves the pipe's bytes to and from
//! the UI's rings, inside a critical section that the interrupt shares. IRQs 19 (USB_HP: isochronous and double-buffered
//! endpoints, none here), 42 (USB wake-up, EXINT 18: not enabled) and 72 (the ACC: its interrupts left off) stay
//! disabled and on the fault path, as every line Ferrite doesn't use.

use crate::chan::{BT_OUT, LINK_BAUD, TERM_IN, TERM_OUT, TERM_WAKE};
use at32_usbd::{at32, Pipe, Usbd};
use core::cell::RefCell;
use critical_section::Mutex;
use embassy_futures::select::select;
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::signal::Signal;
use embassy_time::{Duration, Instant, Timer};

/// The USB interrupt's NVIC priority: below the UARTs (3), the time driver (4) and the executors (5-7), above thread
/// mode. Its work is short (a report into or out of packet memory).
pub const PRIO_USB: u8 = 8;
/// D+ held low this long before the block comes on (as stock's start-up pulse), so a host that still had the
/// bootloader's device, or this image's before a restart, sees it leave.
const PULSE_MS: u32 = 10;
/// Before the bootloader: the device off the bus this long first, so the host sees it go before the bootloader's comes.
const LEAVE_MS: u32 = 50;
/// The ACK to 'U' gets this long to reach the host; the bootloader follows either way, as stock's does.
const ACK_WAIT: Duration = Duration::from_millis(250);

/// The pipe's rings: room for nine reports out (18 ms at one report per 2 ms interval; `TERM_OUT` holds the rest)
/// and two in (`TERM_IN` takes 64 bytes a turn).
type Con = Pipe<512, 128>;

struct Usb {
    dev: Usbd<at32::At32>,
    con: Con,
    /// Bus resets seen when last looked at: a new one starts the pipe over (no host until its handshake).
    resets: u32,
}

static USB: Mutex<RefCell<Option<Usb>>> = Mutex::new(RefCell::new(None));
/// The interrupt saw something: the task's next turn now.
static WAKE: Signal<CriticalSectionRawMutex, ()> = Signal::new();

/// IRQ 20 (`board::LINK_IRQ`): everything the block has pending, and reports moved to and from the pipe.
pub extern "C" fn usb_isr() {
    critical_section::with(|cs| {
        if let Some(u) = USB.borrow_ref_mut(cs).as_mut() {
            u.dev.poll();
            u.dev.pump(&mut u.con);
        }
    });
    WAKE.signal(());
}

/// One turn's moves between the pipe and the UI's rings (interrupts off: the USB interrupt shares the pipe).
#[derive(Default)]
struct Turn {
    /// Bytes from the host went into `TERM_IN`.
    got: bool,
    /// Bytes left `TERM_OUT` (sent or dropped): room again for the terminal.
    took: bool,
    /// A host holds the session and output is waiting: turn again soon.
    busy: bool,
    /// 'U' acknowledged; whether its ACK has reached the host.
    boot: Option<bool>,
}

fn turn(u: &mut Usb) -> Turn {
    let mut t = Turn::default();
    u.dev.poll();
    if u.dev.seen.resets != u.resets {
        u.resets = u.dev.seen.resets;
        u.con.reset();
    }
    let host = u.dev.configured() && u.con.connected;
    // Host -> UI, as much as TERM_IN has room for (the rest waits in the pipe, then in the endpoint).
    while TERM_IN.room() > 0 {
        let Some(c) = u.con.read() else { break };
        TERM_IN.put(c);
        t.got = true;
    }
    // UI -> host while a host has the session; dropped otherwise.
    if host {
        while u.con.room() > 0 {
            let Some(c) = TERM_OUT.get() else { break };
            u.con.write(&[c]);
            t.took = true;
        }
    } else {
        while TERM_OUT.get().is_some() {
            t.took = true;
        }
    }
    u.dev.pump(&mut u.con);
    t.busy = host && TERM_OUT.count() > 0;
    if u.con.boot_asked() {
        t.boot = Some(u.con.pending() == 0 && u.dev.can_send());
    }
    t
}

#[embassy_executor::task]
pub async fn task() {
    at32::clock_hick48_acc();
    at32::disconnect_pulse(|| crate::hal::time::delay_ms_busy(PULSE_MS));
    let mut dev = Usbd::new(at32::At32, crate::hal::sys::uid());
    dev.power_on();
    critical_section::with(|cs| USB.borrow(cs).replace(Some(Usb { dev, con: Con::new(), resets: 0 })));
    crate::hal::irq::enable(at32::IRQ_USB_LP, PRIO_USB);
    let mut boot_at: Option<Instant> = None;
    loop {
        let t = critical_section::with(|cs| USB.borrow_ref_mut(cs).as_mut().map(turn)).unwrap_or_default();
        if t.got || t.took {
            TERM_WAKE.signal(()); // bytes for the UI, or room again for the terminal's rows
        }
        // No rate on USB: `BAUD`'s agreement is taken and nothing changes (the host's side doesn't either).
        let _ = LINK_BAUD.try_take();
        while BT_OUT.get().is_some() {}
        if let Some(gone) = t.boot {
            let at = *boot_at.get_or_insert_with(Instant::now);
            if gone || at.elapsed() >= ACK_WAIT {
                to_bootloader();
            }
        }
        let wait = if t.busy || t.boot.is_some() { 1 } else { 10 };
        select(WAKE.wait(), Timer::after_millis(wait)).await;
    }
}

/// Off the bus now, from any context (registers only): its interrupt off, then `at32::disconnect`. The power-off
/// (`board::PowerHold`) and the bootloader jump; the fault path calls `at32::disconnect` itself (interrupts are off).
pub fn usb_off() {
    crate::hal::irq::disable(at32::IRQ_USB_LP);
    at32::disconnect();
}

// ---- The stock bootloader ('U') ----

/// Set in RAM the start-up doesn't clear, then a reset: the next start jumps to the bootloader before anything else
/// ([`bootloader_if_asked`]). Two words, the second the first's complement, so a power-on's random RAM can't match.
#[link_section = ".uninit.USBBOOT"]
static mut BOOT_FLAG: core::mem::MaybeUninit<[u32; 2]> = core::mem::MaybeUninit::uninit();
const BOOT_MAGIC: u32 = 0x5542_4F4F; // "UBOO"

/// 'U' acknowledged: the radio quiet, off the bus, then a reset into [`bootloader_if_asked`].
///
/// Why through a reset rather than jumping from here as stock does: Ferrite runs the independent watchdog
/// (SAFE-8), which nothing but a reset stops, and stock's app never starts it, so the bootloader has no reason to feed
/// it: jumped into with it running, the bootloader would be reset part way through an update. A reset also stops every
/// peripheral, DMA channel and interrupt this image started, which the bootloader knows nothing of. The start after it
/// sets the clock as stock's app has it when it jumps (the PLL at 120 MHz from the crystal) and jumps with stock's
/// sequence; everything else is as at power-on, which the bootloader handles at every start.
fn to_bootloader() -> ! {
    cortex_m::interrupt::disable();
    crate::board::safe_state();
    usb_off();
    crate::hal::time::delay_ms_busy(LEAVE_MS);
    // SAFETY: interrupts are off and nothing else touches the flag; volatile so the write is made before the reset.
    unsafe { core::ptr::write_volatile(core::ptr::addr_of_mut!(BOOT_FLAG).cast::<[u32; 2]>(), [BOOT_MAGIC, !BOOT_MAGIC]) };
    crate::hal::sys::reboot()
}

/// The first thing `board::init` does: after [`to_bootloader`]'s reset, the flag cleared, the clock as stock's app has
/// it when it jumps (`hal::clock::init`: the PLL at 120 MHz from the 8 MHz crystal), then stock's jump (V0.14
/// 0x08010F82, as `explore/src/exits.rs`): interrupts masked, CONTROL cleared, MSP and the reset vector from the
/// bootloader's table at 0x08000000. `before_ram` has already set the safe state (PC15 holding the power) and
/// cleared every NVIC line and SysTick; no peripheral has been started since the reset, the watchdog included.
/// Returns at once on any other start.
pub fn bootloader_if_asked() {
    // SAFETY: start-up, interrupts masked, nothing else running; the flag's RAM is never initialised, so it is read
    // as plain words (any value is valid).
    let asked = unsafe {
        let f = core::ptr::addr_of_mut!(BOOT_FLAG).cast::<[u32; 2]>();
        let v = core::ptr::read_volatile(f);
        core::ptr::write_volatile(f, [0, 0]);
        v == [BOOT_MAGIC, !BOOT_MAGIC]
    };
    if !asked {
        return;
    }
    crate::hal::clock::init();
    // SAFETY: the jump never returns; the vector table at 0x08000000 is the bootloader's (MSP, reset vector).
    unsafe {
        core::arch::asm!(
            "cpsid i",
            "mov.w r2, #0x08000000",
            "ldr r0, [r2, #4]",
            "movs r1, #0",
            "msr CONTROL, r1",
            "ldr r1, [r2, #0]",
            "msr MSP, r1",
            "blx r0",
            "2:",
            "b 2b",
            options(noreturn)
        )
    }
}
