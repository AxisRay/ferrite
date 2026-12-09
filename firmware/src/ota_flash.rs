//! SRAM-resident self-flasher for AT32F403A Bluetooth / Link OTA updates.
//!
//! Copies a verified plaintext MCU image from external SPI flash (`SPI_BASE = 0x301000`) into internal MCU
//! flash (`APP_BASE = 0x08003000`, up to `0x080FFFFF`, covering both Bank 1 and Bank 2 at 2 KB page granularity),
//! verifies every 32-bit word read-back, and triggers `SYSRESETREQ`.
//!
//! Safety invariants:
//! - Never erases or writes `0x08000000..0x08002FFF` (stock bootloader) or MCU option bytes.
//! - Runs 100% from `.data` (SRAM) with interrupts disabled and zero calls to Flash-resident code.

use core::ptr::{read_volatile, write_volatile};
use ferrite_core::ota::{APP_BASE, MAX_IMAGE, SPI_BASE};

const FLASH_BASE: usize = 0x4002_2000;
const FLASH_BANK2_ADDR: u32 = 0x0808_0000;
const FLASH_KEY1: u32 = 0x4567_0123;
const FLASH_KEY2: u32 = 0xCDEF_89AB;
const FLASH_PAGE: u32 = 2048;

const STS_OBF: u32 = 1 << 0;
const STS_ERR_MASK: u32 = (1 << 2) | (1 << 4);
const STS_ODF: u32 = 1 << 5;

const CTRL_FPRGM: u32 = 1 << 0;
const CTRL_SECERS: u32 = 1 << 1;
const CTRL_ERSTR: u32 = 1 << 6;
const CTRL_OPLK: u32 = 1 << 7;

const SPI2_STS: usize = 0x4000_3808;
const SPI2_DT: usize = 0x4000_380C;
const SPI_STS_RDBF: u32 = 1 << 0;
const SPI_STS_TDBE: u32 = 1 << 1;

const GPIOB_SCR: usize = 0x4001_0C10;
const GPIOB_CLR: usize = 0x4001_0C14;
const FLASH_CS_BIT: u32 = 1 << 12; // PB12

const SCB_AIRCR: usize = 0xE000_ED0C;
const AIRCR_SYSRESETREQ: u32 = 0x05FA_0004;

const WDT_CMD: usize = 0x4000_3000;
const WDT_CMD_RELOAD: u32 = 0xAAAA;

#[inline(always)]
unsafe fn wdt_feed() {
    write_volatile(WDT_CMD as *mut u32, WDT_CMD_RELOAD);
}

#[inline(always)]
unsafe fn spi_cs_low() {
    write_volatile(GPIOB_CLR as *mut u32, FLASH_CS_BIT);
}

#[inline(always)]
unsafe fn spi_cs_high() {
    write_volatile(GPIOB_SCR as *mut u32, FLASH_CS_BIT);
}

#[inline(always)]
unsafe fn spi_xfer(out: u8) -> u8 {
    while read_volatile(SPI2_STS as *const u32) & SPI_STS_TDBE == 0 {}
    write_volatile(SPI2_DT as *mut u32, out as u32);
    while read_volatile(SPI2_STS as *const u32) & SPI_STS_RDBF == 0 {}
    read_volatile(SPI2_DT as *const u32) as u8
}

#[inline(always)]
unsafe fn spi_wait_idle() {
    loop {
        wdt_feed();
        spi_cs_low();
        spi_xfer(0x05); // Read Status Register-1
        let sr1 = spi_xfer(0xFF);
        spi_cs_high();
        if (sr1 & 0x01) == 0 {
            break;
        }
    }
}

#[inline(always)]
unsafe fn spi_read_page(spi_addr: u32, buf: &mut [u8; 2048]) {
    spi_cs_low();
    spi_xfer(0x03);
    spi_xfer((spi_addr >> 16) as u8);
    spi_xfer((spi_addr >> 8) as u8);
    spi_xfer(spi_addr as u8);
    let mut i = 0usize;
    while i < 2048 {
        buf[i] = spi_xfer(0xFF);
        i += 1;
    }
    spi_cs_high();
}

#[inline(always)]
unsafe fn bank_offsets(addr: u32) -> (usize, usize, usize, usize) {
    if addr < FLASH_BANK2_ADDR {
        (FLASH_BASE + 0x04, FLASH_BASE + 0x0C, FLASH_BASE + 0x10, FLASH_BASE + 0x14)
    } else {
        (FLASH_BASE + 0x44, FLASH_BASE + 0x4C, FLASH_BASE + 0x50, FLASH_BASE + 0x54)
    }
}

#[inline(always)]
unsafe fn flash_wait(sts_reg: usize) -> bool {
    while read_volatile(sts_reg as *const u32) & STS_OBF != 0 {}
    let s = read_volatile(sts_reg as *const u32);
    // Clear ODF and error flags by writing 1
    write_volatile(sts_reg as *mut u32, STS_ODF | STS_ERR_MASK);
    (s & STS_ERR_MASK) == 0
}

#[inline(always)]
unsafe fn flash_unlock_both() {
    write_volatile((FLASH_BASE + 0x04) as *mut u32, FLASH_KEY1);
    write_volatile((FLASH_BASE + 0x04) as *mut u32, FLASH_KEY2);
    write_volatile((FLASH_BASE + 0x44) as *mut u32, FLASH_KEY1);
    write_volatile((FLASH_BASE + 0x44) as *mut u32, FLASH_KEY2);
}

#[inline(always)]
unsafe fn flash_lock_both() {
    let c1 = read_volatile((FLASH_BASE + 0x10) as *const u32);
    write_volatile((FLASH_BASE + 0x10) as *mut u32, c1 | CTRL_OPLK);
    let c2 = read_volatile((FLASH_BASE + 0x50) as *const u32);
    write_volatile((FLASH_BASE + 0x50) as *mut u32, c2 | CTRL_OPLK);
}

#[inline(always)]
unsafe fn flash_erase_page(addr: u32) -> bool {
    let (_, sts, ctrl, addr_reg) = bank_offsets(addr);
    if !flash_wait(sts) {
        return false;
    }
    let c = read_volatile(ctrl as *const u32);
    write_volatile(ctrl as *mut u32, c | CTRL_SECERS);
    write_volatile(addr_reg as *mut u32, addr);
    let c = read_volatile(ctrl as *const u32);
    write_volatile(ctrl as *mut u32, c | CTRL_ERSTR);
    let ok = flash_wait(sts);
    let c = read_volatile(ctrl as *const u32);
    write_volatile(ctrl as *mut u32, c & !CTRL_SECERS);
    ok
}

#[inline(always)]
unsafe fn flash_program_word(addr: u32, word: u32) -> bool {
    let (_, sts, ctrl, _) = bank_offsets(addr);
    let c = read_volatile(ctrl as *const u32);
    write_volatile(ctrl as *mut u32, c | CTRL_FPRGM);
    write_volatile(addr as *mut u32, word);
    let ok = flash_wait(sts);
    let c = read_volatile(ctrl as *const u32);
    write_volatile(ctrl as *mut u32, c & !CTRL_FPRGM);
    ok
}

#[inline(always)]
unsafe fn flash_page_from_spi(off: u32, raw_len: u32, page_buf: &mut [u8; 2048], already_erased: bool) -> bool {
    let dst_page = APP_BASE + off;
    let src_page = SPI_BASE + off;

    wdt_feed();
    spi_read_page(src_page, page_buf);
    wdt_feed();

    // Pad tail bytes beyond raw_len with 0xFF
    if off + FLASH_PAGE > raw_len {
        let mut j = raw_len.saturating_sub(off) as usize;
        while j < 2048 {
            page_buf[j] = 0xFF;
            j += 1;
        }
    }

    let mut tries = 0u8;
    while tries < 3 {
        wdt_feed();
        let mut ok = if already_erased && tries == 0 {
            true
        } else {
            flash_erase_page(dst_page)
        };
        wdt_feed();
        if ok {
            let mut w = 0usize;
            while w < 512 {
                if (w & 63) == 0 {
                    wdt_feed();
                }
                let bi = w * 4;
                let word = (page_buf[bi] as u32)
                    | ((page_buf[bi + 1] as u32) << 8)
                    | ((page_buf[bi + 2] as u32) << 16)
                    | ((page_buf[bi + 3] as u32) << 24);
                let target = dst_page + (w as u32) * 4;
                if word != 0xFFFF_FFFF && !flash_program_word(target, word) {
                    ok = false;
                    break;
                }
                if read_volatile(target as *const u32) != word {
                    ok = false;
                    break;
                }
                w += 1;
            }
        }
        if ok {
            return true;
        }
        tries += 1;
    }
    false
}

/// Copies `raw_len` bytes from SPI `SPI_BASE` (`0x301000`) to MCU `APP_BASE` (`0x08003000`) from SRAM and resets.
///
/// Uses caller-supplied `page_buf` (reusing `OtaArena::stage_buf`) so no 2 KB buffer is placed on the main stack.
/// Must ONLY be called after the image has been verified (SHA-256 + header + battery floor) and the radio/store
/// are idle. Never returns.
#[link_section = ".data"]
#[inline(never)]
pub unsafe fn flash_from_spi_and_reboot(raw_len: u32, page_buf: &mut [u8; 2048]) -> ! {
    // Hard bounds check: never touch bootloader (< APP_BASE) or past MCU flash end.
    if raw_len == 0 || (raw_len as usize) > MAX_IMAGE {
        write_volatile(SCB_AIRCR as *mut u32, AIRCR_SYSRESETREQ);
        loop {
            core::arch::asm!("nop");
        }
    }

    // Mask all interrupts so no ISR ever fetches from Flash during erase/program.
    core::arch::asm!("cpsid i", options(nomem, nostack, preserves_flags));
    wdt_feed();
    // Ensure external SPI flash has completed any prior write/erase before touching internal MCU flash.
    spi_wait_idle();

    let aligned_len = (raw_len + FLASH_PAGE - 1) & !(FLASH_PAGE - 1);

    flash_unlock_both();

    // Erase page 0 (0x08003000, containing the "RT-950      " tag at 0x08003700) FIRST so any mid-flash power
    // loss leaves the stock bootloader in its clean "Firmware Error!" recovery state rather than jumping into
    // a half-written image. Program page 0 LAST once all other pages are verified.
    wdt_feed();
    if flash_erase_page(APP_BASE) {
        let mut off = FLASH_PAGE;
        while off < aligned_len && flash_page_from_spi(off, raw_len, page_buf, false) {
            off += FLASH_PAGE;
        }
        if off == aligned_len && !flash_page_from_spi(0, raw_len, page_buf, true) {
            // A failed final attempt may have partially restored the boot marker.
            let _ = flash_erase_page(APP_BASE);
        }
    }

    flash_lock_both();
    wdt_feed();
    core::arch::asm!("dsb", "isb", options(nomem, nostack, preserves_flags));
    write_volatile(SCB_AIRCR as *mut u32, AIRCR_SYSRESETREQ);
    loop {
        core::arch::asm!("nop");
    }
}
