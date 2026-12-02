//! The AT32F403A side: the real [`Regs`], the 48 MHz USB clock, the D+ disconnect pulse, the unique ID and the
//! interrupt numbers. Only this module touches hardware; nothing here runs in the host tests.
//!
//! **The USB clock, as stock V0.14 does it** (`usb_clock48m_select`, 0x08023604, called with 1 from 0x08009C6C):
//! from the PLL, divided to 48 MHz by CRM_CFG's USBDIV for the core clock in `SystemCoreClock` (0x20000000, 120 MHz
//! in V0.14's `.data`): 120 MHz / 2.5, USBDIV = 0x0080_0000. Stock's PLL is HEXT (8 MHz crystal) x 15
//! (0x08023548: HEXTEN, 0x3000 polls for HEXTSTBL, CFG = 0x8035_0000), so stock's USB depends on the crystal:
//! the same code has the other branch, the 48 MHz HICK trimmed by the ACC against the host's SOF (0x08023680), but
//! V0.14 never takes it (its ACC interrupt, IRQ 72, only clears flags). [`clock_hick48_acc`] is that branch, for an
//! image that runs without the PLL (the explore image stays on the 8 MHz HICK, HW.md rule 7); [`clock_pll`] is
//! stock's.

use crate::device::Regs;
use crate::regs::{PMA_BASE, USB_BASE};
use core::ptr::{read_volatile, write_volatile};

/// The block itself.
pub struct At32;

impl Regs for At32 {
    #[inline(always)]
    fn read(&self, off: u32) -> u16 {
        // SAFETY: the USB device registers (0x40005C00-0x40005C50), 32-bit wide, upper half reserved.
        unsafe { read_volatile((USB_BASE + off) as *const u32) as u16 }
    }
    #[inline(always)]
    fn write(&mut self, off: u32, v: u16) {
        // SAFETY: as above.
        unsafe { write_volatile((USB_BASE + off) as *mut u32, v as u32) }
    }
    #[inline(always)]
    fn pma_read(&self, addr: u16) -> u16 {
        // SAFETY: packet memory, 16 bits in each 32-bit word ("2 x 16-bit" access, as stock and the STM32F103).
        unsafe { read_volatile((PMA_BASE + 2 * addr as u32) as *const u32) as u16 }
    }
    #[inline(always)]
    fn pma_write(&mut self, addr: u16, v: u16) {
        // SAFETY: as above.
        unsafe { write_volatile((PMA_BASE + 2 * addr as u32) as *mut u32, v as u32) }
    }
}

/// Interrupts (AT32F403A numbering, as the vector table of V0.14 has them).
pub const IRQ_USB_HP: u16 = 19; // USB high priority / CAN1 TX (stock: an empty handler)
pub const IRQ_USB_LP: u16 = 20; // USB low priority / CAN1 RX0 (stock: the whole USB interrupt routine)
pub const IRQ_USB_WAKEUP: u16 = 42; // EXINT line 18 (stock: clears the line)
pub const IRQ_ACC: u16 = 72; // the HICK auto clock calibration

const CRM: u32 = 0x4002_1000;
const CRM_CFG: u32 = CRM + 0x04;
const CRM_APB2EN: u32 = CRM + 0x18;
const CRM_APB1EN: u32 = CRM + 0x1C;
const CRM_MISC1: u32 = CRM + 0x30;
/// Called CRM_MISC2 in Ferrite's HAL (its auto-step bits 4-5); Artery's headers name the HICK_TO_USB bit here.
const CRM_MISC2: u32 = CRM + 0x54;
const APB1EN_USB: u32 = 1 << 23;
const APB2EN_ACC: u32 = 1 << 22;
const APB2EN_GPIOA: u32 = 1 << 2;
const MISC1_HICKDIV: u32 = 1 << 25; // HICK to USB / SCLK switch undivided (48 MHz)
const MISC2_HICK_TO_USB: u32 = 1 << 8;
const CFG_USBDIV_MASK: u32 = 0x08C0_0000;

/// USBDIV for a 120 MHz PLL: / 2.5 (stock's value).
pub const USBDIV_120MHZ: u32 = 0x0080_0000;
/// USBDIV for a 48 MHz PLL: / 1.
pub const USBDIV_48MHZ: u32 = 0x0040_0000;
/// USBDIV for 72 MHz: / 1.5; 96: / 2; 144: / 3; 192: / 4 (stock's table).
pub const USBDIV_72MHZ: u32 = 0;
pub const USBDIV_96MHZ: u32 = 0x00C0_0000;
pub const USBDIV_144MHZ: u32 = 0x0840_0000;
pub const USBDIV_192MHZ: u32 = 0x0880_0000;

const ACC: u32 = 0x4001_5800;
const ACC_CTRL1: u32 = ACC + 0x04;
const ACC_C1: u32 = ACC + 0x0C;
const ACC_C2: u32 = ACC + 0x10;
const ACC_C3: u32 = ACC + 0x14;
const ACC_CALON: u32 = 1 << 0;
const ACC_ENTRIM: u32 = 1 << 1;

const GPIOA_CRH: u32 = 0x4001_0804;
const GPIOA_BRR: u32 = 0x4001_0814;

#[inline(always)]
fn rd(a: u32) -> u32 {
    // SAFETY: only the CRM, ACC, GPIOA and UID addresses above.
    unsafe { read_volatile(a as *const u32) }
}
#[inline(always)]
fn wr(a: u32, v: u32) {
    // SAFETY: as above.
    unsafe { write_volatile(a as *mut u32, v) }
}

/// The USB clock from the PLL: `usbdiv` one of the `USBDIV_*` for the PLL's frequency. Then the USB block's clock.
pub fn clock_pll(usbdiv: u32) {
    wr(CRM_CFG, rd(CRM_CFG) & !CFG_USBDIV_MASK | usbdiv);
    wr(CRM_MISC2, rd(CRM_MISC2) & !MISC2_HICK_TO_USB);
    wr(CRM_APB1EN, rd(CRM_APB1EN) | APB1EN_USB);
}

/// The USB clock from the HICK at 48 MHz, kept within USB's tolerance by the ACC against the host's 1 ms SOF (no
/// crystal needed; the core clock is untouched: with HICK_TO_SCLK clear SCLK stays on HICK / 6 = 8 MHz).
/// Stock's dormant branch, with its window: C1 7990, C2 8000, C3 8010. Its ACC interrupts are left off.
pub fn clock_hick48_acc() {
    wr(CRM_MISC1, rd(CRM_MISC1) | MISC1_HICKDIV);
    wr(CRM_MISC2, rd(CRM_MISC2) | MISC2_HICK_TO_USB);
    wr(CRM_APB2EN, rd(CRM_APB2EN) | APB2EN_ACC);
    wr(ACC_C1, 7990);
    wr(ACC_C2, 8000);
    wr(ACC_C3, 8010);
    wr(ACC_CTRL1, rd(ACC_CTRL1) | ACC_ENTRIM | ACC_CALON);
    wr(CRM_APB1EN, rd(CRM_APB1EN) | APB1EN_USB);
}

/// D+ (PA12) held low for `hold`, then let go (input floating): a host that still had the bootloader's device sees
/// it leave, and enumerates ours when the block comes on. Stock does it at start (pinmap.md, PA12). Call before
/// [`crate::Usbd::power_on`]; never touches PA11.
pub fn disconnect_pulse(hold: impl FnOnce()) {
    wr(CRM_APB2EN, rd(CRM_APB2EN) | APB2EN_GPIOA);
    let crh = rd(GPIOA_CRH) & !(0xF << 16);
    wr(GPIOA_BRR, 1 << 12);
    wr(GPIOA_CRH, crh | (0x2 << 16)); // output push-pull, 2 MHz, low
    hold();
    wr(GPIOA_CRH, crh | (0x4 << 16)); // input floating: the USB block owns the pin
}

/// The chip's unique ID, three words.
pub fn uid() -> [u32; 3] {
    let a = crate::desc::UID_ADDR;
    [rd(a), rd(a + 4), rd(a + 8)]
}
