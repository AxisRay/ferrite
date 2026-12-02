//! The two ways out, from every page and from the fault path: off (PC15 low) and the stock bootloader.
use crate::board::{KEY_EXIT, POWER_HOLD, POWER_SW};
use crate::hal::gpio::Mode;
use crate::hal::{irq, time, wr};
use crate::screen::Screen;
use ferrite_explore::pages::{self, View};

/// What [`power_off`] leaves on the About page when the radio is still running afterwards.
pub const STILL_ON: &str = "PC15 low did not switch off: still running";

fn say(lcd: Option<&mut Screen>, title: &[u8], lines: &[&[u8]]) {
    if let Some(lcd) = lcd {
        let mut sc = pages::Screen::default();
        pages::message(title, lines, &mut sc);
        View::new().draw(lcd, &sc);
    }
}

/// Busy ms (the cycle counter: works with interrupts off, in the fault path too).
fn wait_ms(ms: u32) {
    time::delay_ms_busy(ms)
}

/// The power knob held down (PE0 low).
pub fn knob_down() -> bool {
    !POWER_SW.read()
}

/// The key on PC1 held down.
pub fn pc1_down() -> bool {
    !KEY_EXIT.read()
}

/// Off as stock switches off (0x08010E4A: PC15 low): the power hold released. The knob is still held when this
/// runs and may keep the radio powered while it is, so the hold stays released until the knob has been let go for
/// 1.5 s. Still running then: PC15 back high, and the reason for the About page.
pub fn power_off(mut lcd: Option<&mut Screen>) -> &'static str {
    say(
        lcd.as_deref_mut(),
        b"Switching off",
        &[b"PC15 (power hold) is low now.", b"Let go of the knob: the radio should go off."],
    );
    POWER_HOLD.output(false, Mode::OutPp);
    // up to 30 s for the knob to be let go, then 1.5 s for the supply to fall
    let mut up = 0;
    for _ in 0..3000 {
        up = if knob_down() { 0 } else { up + 1 };
        if up >= 5 {
            break;
        }
        wait_ms(10);
    }
    wait_ms(1500);
    POWER_HOLD.output(true, Mode::OutPp);
    say(lcd, b"Still running", &[STILL_ON.as_bytes(), b"Write this down. Back to the pages."]);
    wait_ms(1500);
    STILL_ON
}

/// The stock bootloader, entered as stock's app does on the CPS 'U' command (V0.14 0x08010F76: an ack, a
/// "firmware upgrading" popup with the backlight on, then 0x08010F82):
///
/// ```text
/// cpsid i; r2 = 0x08000000; r0 = [r2 + 4]; CONTROL = 0; MSP = [r2]; blx r0
/// ```
///
/// No RAM flag is set (0x0800F69C only draws the popup and sets the backlight), VTOR isn't touched (stock's app
/// sets its own at start, so the bootloader must set its own too). Before it, this image's own interrupts are
/// stopped (its three receivers and SysTick off, every NVIC line disabled and cleared) and the GPS and Bluetooth
/// modules powered down: stock jumps with its own left running, but the bootloader has no handlers for ours.
pub fn bootloader(lcd: Option<&mut Screen>) -> ! {
    say(lcd, b"Bootloader", &[b"Starting the stock bootloader.", b"Nothing was written."]);
    wait_ms(300);
    cortex_m::interrupt::disable();
    crate::listen::stop_all();
    // the modules this image may have powered: GPS and Bluetooth off again
    crate::board::GPS_PWR_N.output(true, Mode::OutPp);
    crate::board::BT_CTL.output(false, Mode::OutPp);
    crate::board::BT_PWR.output(false, Mode::OutPp);
    wr(crate::SYST_CSR, 0);
    irq::disable_all();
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
