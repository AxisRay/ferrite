//! The way into the stock bootloader after a reset, for the RM-08's images that answer 'U' over USB (the firmware's
//! link task, `rm08_link.rs`, and the reader image, `reader/src/rm08.rs`): a flag in RAM the start-up doesn't clear,
//! a reset, then at the next start, before anything else, stock's jump.

/// Set in RAM the start-up doesn't clear, then a reset: the next start jumps to the bootloader before anything else
/// ([`bootloader_if_asked`]). Two words, the second the first's complement, so a power-on's random RAM can't match.
#[link_section = ".uninit.USBBOOT"]
static mut BOOT_FLAG: core::mem::MaybeUninit<[u32; 2]> = core::mem::MaybeUninit::uninit();
const BOOT_MAGIC: u32 = 0x5542_4F4F; // "UBOO"

/// The flag set, then a reset: the next start jumps to the bootloader ([`bootloader_if_asked`]). The caller has the
/// radio quiet and off the USB bus first, interrupts off.
pub fn reset_into_bootloader() -> ! {
    // SAFETY: interrupts are off and nothing else touches the flag; volatile so the write is made before the reset.
    unsafe { core::ptr::write_volatile(core::ptr::addr_of_mut!(BOOT_FLAG).cast::<[u32; 2]>(), [BOOT_MAGIC, !BOOT_MAGIC]) };
    crate::hal::sys::reboot()
}

/// The first thing `board::init` does: after [`reset_into_bootloader`]'s reset, the flag cleared, the clock as
/// stock's app has it when it jumps (`hal::clock::init`: the PLL at 120 MHz from the 8 MHz crystal), then stock's
/// jump (V0.14 0x08010F82, as `explore/src/exits.rs`): interrupts masked, CONTROL cleared, MSP and the reset vector
/// from the bootloader's table at 0x08000000. `before_ram` has already set the safe state (PC15 holding the power)
/// and cleared every NVIC line and SysTick; no peripheral has been started since the reset, the watchdog included.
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
