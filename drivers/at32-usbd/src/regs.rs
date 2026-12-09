//! The USBFS device block's registers. The AT32F403A's is register-compatible with the STM32F103's USB device
//! peripheral, which stock V0.14 shows (it is built on ST's usb_lib, as Artery's own older library is):
//! - the interrupt routine (IRQ 20, 0x08026248) reads ISTR at 0x40005C44 and clears RESET / ERR / WKUP by writing
//!   0xFBFF / 0xDFFF / 0xEFFF; CNTR is 0x40005C40 (power-on: 1, then 0, ISTR = 0, mask 0x1C00, later 0xBF00);
//!   BTABLE 0x40005C50; DADDR 0x40005C4C;
//! - endpoint registers from 0x40005C00, changed with the toggle-on-write rules (EP0's handler, 0x0800AD9E,
//!   flips STAT_RX with XOR 0x1000 / 0x2000 and STAT_TX with 0x10 / 0x20, and ORs in CTR_RX | CTR_TX);
//! - packet memory at 0x40006000 (a RAM pointer, 0x20000EE8), 16 bits in each 32-bit word: buffer address `a` is
//!   at 0x40006000 + 2a (0x080236E8 reads EP0's ADDR_RX as `*(u16 *)(pma + (btable + 4) * 2)`).
//!
//! Offsets here are from [`USB_BASE`]; packet-memory addresses are the USB block's own (bytes, even).

pub const USB_BASE: u32 = 0x4000_5C00;
pub const PMA_BASE: u32 = 0x4000_6000;

pub const fn epr(n: u8) -> u32 {
    4 * n as u32
}
pub const CNTR: u32 = 0x40;
pub const ISTR: u32 = 0x44;
pub const FNR: u32 = 0x48;
pub const DADDR: u32 = 0x4C;
pub const BTABLE: u32 = 0x50;

// CNTR
pub const CNTR_CTRM: u16 = 1 << 15;
pub const CNTR_RESETM: u16 = 1 << 10;
pub const CNTR_FRES: u16 = 1 << 0;
pub const CNTR_PDWN: u16 = 1 << 1;

// ISTR (CTR, DIR and EP_ID read only; the rest cleared by writing 0)
pub const ISTR_CTR: u16 = 1 << 15;
pub const ISTR_PMAOVR: u16 = 1 << 14;
pub const ISTR_ERR: u16 = 1 << 13;
pub const ISTR_WKUP: u16 = 1 << 12;
pub const ISTR_SUSP: u16 = 1 << 11;
pub const ISTR_RESET: u16 = 1 << 10;
pub const ISTR_SOF: u16 = 1 << 9;
pub const ISTR_ESOF: u16 = 1 << 8;
pub const ISTR_EP_ID: u16 = 0x000F;

pub const DADDR_EF: u16 = 1 << 7;

// EPnR
pub const EP_CTR_RX: u16 = 1 << 15;
pub const EP_DTOG_RX: u16 = 1 << 14;
pub const EP_STAT_RX: u16 = 3 << 12;
pub const EP_SETUP: u16 = 1 << 11;
pub const EP_TYPE: u16 = 3 << 9;
pub const EP_KIND: u16 = 1 << 8;
pub const EP_CTR_TX: u16 = 1 << 7;
pub const EP_DTOG_TX: u16 = 1 << 6;
pub const EP_STAT_TX: u16 = 3 << 4;
pub const EP_EA: u16 = 0x000F;
/// The bits a write keeps as they are when written back unchanged (ST's EPREG_MASK).
pub const EPREG_MASK: u16 = EP_CTR_RX | EP_SETUP | EP_TYPE | EP_KIND | EP_CTR_TX | EP_EA;

pub const TYPE_BULK: u16 = 0 << 9;
pub const TYPE_CONTROL: u16 = 1 << 9;
pub const TYPE_INTERRUPT: u16 = 3 << 9;
/// Isochronous: always double-buffered here, the data toggle choosing the buffer (DTOG_TX for IN: 0 the TX fields' buffer
/// next, 1 the RX fields'; DTOG_RX for OUT likewise), the status staying VALID; the hardware flips the toggle after each
/// transaction.
pub const TYPE_ISO: u16 = 2 << 9;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u16)]
pub enum Stat {
    Disabled = 0,
    Stall = 1,
    Nak = 2,
    Valid = 3,
}

/// The value to write to an EPnR at `cur` so STAT_TX becomes `s` and nothing else changes (CTR bits written 1:
/// kept; the other toggle bits written 0: kept).
pub const fn with_stat_tx(cur: u16, s: Stat) -> u16 {
    ((cur & (EPREG_MASK | EP_STAT_TX)) ^ ((s as u16) << 4)) | EP_CTR_RX | EP_CTR_TX
}

pub const fn with_stat_rx(cur: u16, s: Stat) -> u16 {
    ((cur & (EPREG_MASK | EP_STAT_RX)) ^ ((s as u16) << 12)) | EP_CTR_RX | EP_CTR_TX
}

/// Clears CTR_RX only (CTR_TX written 1: a completion arriving meanwhile is not lost).
pub const fn clear_ctr_rx(cur: u16) -> u16 {
    (cur & EPREG_MASK & !EP_CTR_RX) | EP_CTR_TX
}

pub const fn clear_ctr_tx(cur: u16) -> u16 {
    (cur & EPREG_MASK & !EP_CTR_TX) | EP_CTR_RX
}

/// Type and address, every toggle bit kept.
pub const fn with_type(cur: u16, ty: u16, ea: u16) -> u16 {
    (cur & EPREG_MASK & !(EP_TYPE | EP_EA | EP_KIND)) | ty | ea | EP_CTR_RX | EP_CTR_TX
}

/// Both data toggles back to DATA0 (write 1 where the bit is set now).
pub const fn reset_dtogs(cur: u16) -> u16 {
    (cur & (EPREG_MASK | EP_DTOG_RX | EP_DTOG_TX)) | EP_CTR_RX | EP_CTR_TX
}

/// COUNTn_RX for a buffer of `n` bytes (n <= 62 in 2-byte blocks, else 32-byte blocks).
pub const fn count_rx_blocks(n: u16) -> u16 {
    if n > 62 {
        0x8000 | ((n / 32 - 1) << 10)
    } else {
        (n / 2) << 10
    }
}

/// Packet memory layout (stock's, 0x0800D880): buffer table at 0, EP0 OUT 0x18, EP0 IN 0x58, EP1 IN 0x100,
/// EP1 OUT 0x180, 64 bytes each.
pub const BTABLE_ADDR: u16 = 0x000;
pub const EP0_RX: u16 = 0x018;
pub const EP0_TX: u16 = 0x058;
pub const EP1_TX: u16 = 0x100;
pub const EP1_RX: u16 = 0x180;

/// Packet memory with the audio function (LINK-78), still in the 512 bytes (CAN's share untouched, CRM_MISC1's
/// USBBUFS left 0, so the stock bootloader finds the block as it expects): the table for four endpoints at 0, then
/// 64 bytes each for EP0 and EP1 both ways, then the isochronous endpoints' two buffers each (40 bytes, room for
/// 34): EP2 IN at 0x120 and 0x148, EP3 OUT at 0x170 and 0x198; to 0x1C0.
pub mod audio {
    pub const EP0_RX: u16 = 0x020;
    pub const EP0_TX: u16 = 0x060;
    pub const EP1_TX: u16 = 0x0A0;
    pub const EP1_RX: u16 = 0x0E0;
    pub const EP2_TX0: u16 = 0x120;
    pub const EP2_TX1: u16 = 0x148;
    pub const EP3_RX0: u16 = 0x170;
    pub const EP3_RX1: u16 = 0x198;
    pub const END: u16 = 0x1C0;
    /// Each isochronous buffer's room.
    pub const ISO_BUF: u16 = 40;
}

/// Where EP0's and EP1's buffers are: stock's layout, or the audio one's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layout {
    pub ep0_rx: u16,
    pub ep0_tx: u16,
    pub ep1_tx: u16,
    pub ep1_rx: u16,
}

pub const STOCK_LAYOUT: Layout = Layout { ep0_rx: EP0_RX, ep0_tx: EP0_TX, ep1_tx: EP1_TX, ep1_rx: EP1_RX };
pub const AUDIO_LAYOUT: Layout =
    Layout { ep0_rx: audio::EP0_RX, ep0_tx: audio::EP0_TX, ep1_tx: audio::EP1_TX, ep1_rx: audio::EP1_RX };

/// Buffer-table entries for endpoint `n`.
pub const fn addr_tx(n: u8) -> u16 {
    BTABLE_ADDR + 8 * n as u16
}
pub const fn count_tx(n: u8) -> u16 {
    addr_tx(n) + 2
}
pub const fn addr_rx(n: u8) -> u16 {
    addr_tx(n) + 4
}
pub const fn count_rx(n: u8) -> u16 {
    addr_tx(n) + 6
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stat_writes_flip_only_what_changes() {
        // STAT_TX NAK (10) -> VALID (11): write 01 in STAT_TX; STAT_RX bits written 0.
        let cur = EP_CTR_RX | TYPE_CONTROL | (2 << 4) | (3 << 12) | EP_DTOG_RX;
        let w = with_stat_tx(cur, Stat::Valid);
        assert_eq!(w & EP_STAT_TX, 1 << 4);
        assert_eq!(w & (EP_STAT_RX | EP_DTOG_RX | EP_DTOG_TX), 0);
        assert_eq!(w & (EP_CTR_RX | EP_CTR_TX), EP_CTR_RX | EP_CTR_TX);
        assert_eq!(w & EP_TYPE, TYPE_CONTROL);
        // The XOR stock's EP0 handler uses for STAT_RX VALID from NAK: 0x1000.
        assert_eq!(with_stat_rx(2 << 12, Stat::Valid) & EP_STAT_RX, 0x1000);
    }

    #[test]
    fn count_rx_for_64() {
        assert_eq!(count_rx_blocks(64), 0x8400);
        assert_eq!(count_rx_blocks(8), 4 << 10);
    }

    #[test]
    fn audio_layout_fits_and_never_overlaps() {
        let mut spans = [
            (0, 4 * 8),
            (audio::EP0_RX, 64),
            (audio::EP0_TX, 64),
            (audio::EP1_TX, 64),
            (audio::EP1_RX, 64),
            (audio::EP2_TX0, audio::ISO_BUF),
            (audio::EP2_TX1, audio::ISO_BUF),
            (audio::EP3_RX0, audio::ISO_BUF),
            (audio::EP3_RX1, audio::ISO_BUF),
        ];
        spans.sort();
        for w in spans.windows(2) {
            assert!(w[0].0 + w[0].1 <= w[1].0, "{w:?}");
        }
        let last = spans[spans.len() - 1];
        assert_eq!(last.0 + last.1, audio::END);
        assert!(audio::END <= 512);
        assert!(audio::ISO_BUF as usize >= crate::desc::AUDIO_PACKET);
    }

    #[test]
    fn clearing_ctr() {
        let cur = EP_CTR_RX | EP_CTR_TX | 1;
        assert_eq!(clear_ctr_rx(cur), EP_CTR_TX | 1);
        assert_eq!(clear_ctr_tx(cur), EP_CTR_RX | 1);
    }
}
