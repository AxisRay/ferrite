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
//! - **A USB sound card beside it** (LINK-78, decided Dec 8, 2026; the app's descriptors only, the bootloader's are
//!   untouched): the device is composite, stock's HID interface 0 unchanged and a USB Audio Class 1 function joined to
//!   it (`at32_usbd::desc::CONFIG_AUDIO`) and named "Ferrite" (the product string), 16 kHz mono 16-bit each way. Radio to PC: while the host has the IN
//!   stream's alternate 1 ([`uac_in_on`]) the DSP task captures and hands each half's decoder samples to [`uac_rx`]
//!   (LINK-13.8's gain, silence while nothing is heard, 24 to 16 kHz) into a ring the interrupt empties a packet a
//!   millisecond ([`at32_usbd::uac`]). PC to radio: counted and dropped ([`UAC_OUT`]); nothing here keys the
//!   transmitter (LINK-13.2 is a later step). The capture holds the clock at the build's speed (PWR-26.4) while it
//!   runs; the endpoints' two buffers each way ride out the governor's ~0.7 ms with interrupts off at other times.
//! - **Stock's update path**: 'U' after the handshake is answered ACK (stock's reply), then the stock bootloader
//!   ([`to_bootloader`]). Every other stock command gets 0xE3, a damaged report 0xE4, as stock.
//! - **The USB clock**: the 48 MHz HICK trimmed by the ACC against the host's SOF (`at32::clock_hick48_acc`), not
//!   stock's PLL / 2.5: Ferrite's governor moves the PLL between 24, 120 and 240 MHz (through the 8 MHz crystal while
//!   it switches), and no USBDIV makes 48 MHz from 24 or 240. The HICK runs whatever the PLL does; the clock switch
//!   only holds interrupts off for about 0.7 ms, which the endpoints ride out NAKing (the host polls every 2 ms).
//! - **Leaving the bus** (`at32::disconnect`: the block reset and powered down, D+ held low): the fault path, the
//!   power-off ([`usb_off`]) and the bootloader jump.
//! - No link on the mic: UART4 is the hand mic's line (`board::MIC_RX`); the input task listens and sends only the
//!   mic's 3-byte reply (`rm08_input`).
//! - No Bluetooth link: the RM-08's module is another one with another command set (an audio module, not a data
//!   bridge); its own task drives it (`tasks::bt08`, board/rm08_bt.rs). What the UI queues for a Bluetooth link is
//!   dropped here.
//!
//! The USB interrupt (IRQ 20, USB_LP / CAN1_RX0, as stock's vector table has it; priority [`PRIO_USB`], below the three
//! executors) handles the block and moves reports to and from the pipe; this task moves the pipe's bytes to and from
//! the UI's rings, inside a critical section that the interrupt shares. IRQs 19 (USB_HP: isochronous and double-buffered
//! endpoints, none here), 42 (USB wake-up, EXINT 18: not enabled) and 72 (the ACC: its interrupts left off) stay
//! disabled and on the fault path, as every line Ferrite doesn't use.

use crate::chan::{BT_OUT, LINK_BAUD, TERM_IN, TERM_OUT, TERM_WAKE};
use at32_usbd::{at32, AudioHooks, Pipe, Usbd};
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};
use at32_usbd::uac;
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

// ---- The USB sound card (LINK-78) ----

/// Receive audio at 16 kHz, from the DSP task to the interrupt.
static UAC_RING: uac::Ring<{ uac::RING }> = uac::Ring::new();
/// The interrupt's packet sizes (its own, inside its critical section).
static UAC_PACER: Mutex<RefCell<uac::Pacer>> = Mutex::new(RefCell::new(uac::Pacer::new()));
/// The host streams from the IN interface (its alternate 1).
static UAC_IN: AtomicBool = AtomicBool::new(false);
/// The tap starts over (its gain and phase) at the next half: a stream just started.
static UAC_FRESH: AtomicBool = AtomicBool::new(false);
/// What the PC sent (LINK-13.2's hook: counted, never played or keyed).
pub static UAC_OUT: uac::OutStats = uac::OutStats::new();

/// The tap's own state: the DSP task's only.
struct Tap {
    to16: uac::To16k,
    agc: ferrite_core::rxlevel::Agc,
}
static TAP: Mutex<RefCell<Tap>> = Mutex::new(RefCell::new(Tap { to16: uac::To16k::new(), agc: ferrite_core::rxlevel::Agc::new() }));

/// The host streams receive audio (the DSP task captures for it).
pub fn uac_in_on() -> bool {
    UAC_IN.load(Relaxed)
}

/// The DSP task's decoder samples of one capture half (24 kHz), to the IN stream: LINK-13.8's gain (its own, held
/// while nothing is heard), silence while nothing is, then 16 kHz into the ring.
pub fn uac_rx(x: &[i16]) {
    if !uac_in_on() {
        return;
    }
    let open = ferrite_core::rxaudio::unpack_source(crate::chan::AUDIO_SRC.load(Relaxed)).1 & ferrite_core::rxaudio::SQ_OPEN != 0;
    critical_section::with(|cs| {
        let mut t = TAP.borrow_ref_mut(cs);
        if UAC_FRESH.swap(false, Relaxed) {
            *t = Tap { to16: uac::To16k::new(), agc: ferrite_core::rxlevel::Agc::new() };
        }
        let mut y = [0i16; ferrite_core::rxlevel::CHUNK];
        for c in x.chunks(ferrite_core::rxlevel::CHUNK) {
            let y = &mut y[..c.len()];
            y.copy_from_slice(c);
            t.agc.chunk(y, open);
            for &v in y.iter() {
                t.to16.push(if open { v } else { 0 }, |s| UAC_RING.push(s));
            }
        }
    });
}

/// EP2 IN wants its next packet (the USB interrupt).
fn uac_fill(b: &mut [u8; at32_usbd::desc::AUDIO_PACKET]) -> usize {
    critical_section::with(|cs| uac::fill(&UAC_RING, &mut UAC_PACER.borrow_ref_mut(cs), b))
}

/// EP3 OUT brought a packet (the USB interrupt): counted and dropped.
fn uac_sink(b: &[u8]) {
    UAC_OUT.packet(b);
}

/// A stream's alternate setting changed (the USB interrupt). The IN stream starting begins empty and unprimed; the
/// link task tells the DSP task at its next turn.
fn uac_alt(iface: u8, alt: u8) {
    if iface == at32_usbd::desc::AUDIO_IN_IF {
        if alt == 1 {
            UAC_RING.clear();
            critical_section::with(|cs| *UAC_PACER.borrow_ref_mut(cs) = uac::Pacer::new());
            UAC_FRESH.store(true, Relaxed);
        }
        UAC_IN.store(alt == 1, Relaxed);
        WAKE.signal(());
    }
}

const HOOKS: AudioHooks = AudioHooks { fill: uac_fill, sink: uac_sink, alt: uac_alt };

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
    let mut dev = Usbd::new_audio(at32::At32, crate::hal::sys::uid(), HOOKS);
    dev.power_on();
    critical_section::with(|cs| USB.borrow(cs).replace(Some(Usb { dev, con: Con::new(), resets: 0 })));
    crate::hal::irq::enable(at32::IRQ_USB_LP, PRIO_USB);
    let mut boot_at: Option<Instant> = None;
    // LINK-78: whether the DSP task was last told of the IN stream on or off (`Audio(0)` makes it look at
    // `board::rx_tap_on` again; on the RM-08 nothing else sends it but 0: `model::LINK_AUDIO`)
    let mut told_in = false;
    loop {
        let on = uac_in_on();
        if on != told_in && crate::chan::DSP.try_send(ferrite_core::msg::DspCmd::Audio(0)).is_ok() {
            told_in = on;
        }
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

/// The flag that survives the reset and the jump itself, shared with the reader image's RM-08 build.
#[path = "rm08_boot.rs"]
mod boot;
pub use boot::bootloader_if_asked;

/// 'U' acknowledged: the radio quiet, off the bus, then a reset into [`bootloader_if_asked`]
/// (`boot::reset_into_bootloader`).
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
    // With the watchdog off (development, `board::WATCHDOG`), straight in with no reset: a reset switches the RM-08
    // off. With it on, only a reset stops it, and the radio then needs the knob (or the keys) to come back.
    if crate::board::WATCHDOG {
        boot::reset_into_bootloader()
    } else {
        boot::jump_into_bootloader()
    }
}
