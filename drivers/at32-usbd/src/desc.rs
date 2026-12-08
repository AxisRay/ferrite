//! The RM-08's USB identity: the descriptors stock V0.14 sends, byte for byte (its tables at 0x0806A2A6-0x0806A3A4,
//! listed by the `ONE_DESCRIPTOR` table in `.data` at 0x20000E20 and 0x20000E70). They are Artery's "custom HID"
//! demo descriptors with Radtel's VID/PID: device 2E3C:5745, one HID interface, EP1 IN and EP1 OUT interrupt,
//! 64 bytes, every 2 ms, and a report descriptor whose report 0xF0 is 63 bytes each way (with the ID, 64). Reports
//! 2-5 (Artery's demo LEDs and button) are declared but stock never uses them. A host can't tell our image from stock
//! by its descriptors; the handshake reply tells them apart ([`crate::frame::FERRITE_HELLO`]).
//!
//! The tables are `static`s, not `const`s: each then keeps a named section, which Ferrite's firmware leaves in its
//! fast flash (an unnamed constant goes to the slow part, and endpoint 0 answers from the USB interrupt).

/// Device: USB 2.00, class per interface, EP0 64 bytes, VID 0x2E3C, PID 0x5745, bcdDevice 2.00, strings 1/2/3.
pub static DEVICE: [u8; 18] = [
    0x12, 0x01, 0x00, 0x02, 0x00, 0x00, 0x00, 0x40, 0x3C, 0x2E, 0x45, 0x57, 0x00, 0x02, 0x01, 0x02, 0x03, 0x01,
];

pub const VID: u16 = 0x2E3C;
pub const PID: u16 = 0x5745;

/// Configuration 1 (41 bytes): self-powered, 100 mA; interface 0 HID (no subclass, no protocol) with two endpoints;
/// HID 1.10 with a 126-byte report descriptor; EP 0x81 IN interrupt 64 bytes interval 2, EP 0x01 OUT the same.
pub static CONFIG: [u8; 41] = [
    0x09, 0x02, 0x29, 0x00, 0x01, 0x01, 0x00, 0xC0, 0x32, // configuration
    0x09, 0x04, 0x00, 0x00, 0x02, 0x03, 0x00, 0x00, 0x00, // interface
    0x09, 0x21, 0x10, 0x01, 0x00, 0x01, 0x22, 0x7E, 0x00, // HID
    0x07, 0x05, 0x81, 0x03, 0x40, 0x00, 0x02, // EP1 IN
    0x07, 0x05, 0x01, 0x03, 0x40, 0x00, 0x02, // EP1 OUT
];

/// The HID class descriptor alone (GET_DESCRIPTOR 0x21): the 9 bytes inside [`CONFIG`].
pub const HID_OFFSET: usize = 18;

/// Report descriptor (126 bytes): vendor page 0xFF00; reports 2, 3, 4 (1 x 63 bytes feature and output), 5 (bits,
/// input and feature); report 0xF0: usage 6, 63 bytes output; usage 7, 63 bytes input.
pub static REPORT: [u8; 126] = [
    0x06, 0xFF, 0x00, 0x09, 0x01, 0xA1, 0x01, //
    0x85, 0x02, 0x09, 0x02, 0x15, 0x00, 0x25, 0x01, 0x75, 0x08, 0x95, 0x3F, 0xB1, 0x82, 0x85, 0x02, 0x09, 0x02, 0x91,
    0x82, //
    0x85, 0x03, 0x09, 0x03, 0x15, 0x00, 0x25, 0x01, 0x75, 0x08, 0x95, 0x3F, 0xB1, 0x82, 0x85, 0x03, 0x09, 0x03, 0x91,
    0x82, //
    0x85, 0x04, 0x09, 0x04, 0x15, 0x00, 0x25, 0x01, 0x75, 0x08, 0x95, 0x3F, 0xB1, 0x82, 0x85, 0x04, 0x09, 0x04, 0x91,
    0x82, //
    0x85, 0x05, 0x09, 0x05, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01, 0x81, 0x82, 0x09, 0x05, 0x75, 0x01, 0xB1, 0x82, 0x75,
    0x07, 0x81, 0x83, 0x85, 0x05, 0x75, 0x07, 0xB1, 0x83, //
    0x85, 0xF0, 0x09, 0x06, 0x15, 0x00, 0x26, 0x00, 0xFF, 0x75, 0x08, 0x95, 0x3F, 0x91, 0x02, //
    0x85, 0xF0, 0x09, 0x07, 0x15, 0x00, 0x26, 0x00, 0xFF, 0x75, 0x08, 0x95, 0x3F, 0x81, 0x82, //
    0xC0,
];

/// String 0: US English.
pub static LANG: [u8; 4] = [0x04, 0x03, 0x09, 0x04];
/// String 1: "USBHID " padded with NULs to 36 bytes, as stock sends it.
pub static MANUFACTURER: [u8; 36] = utf16_padded(b"USBHID ");
/// String 2: "Custm HID" (stock's spelling, V0.14 0x0806A387) padded with NULs to 30 bytes.
pub static PRODUCT: [u8; 30] = utf16_padded(b"Custm HID");
/// String 3 is the serial number from the chip's unique ID: [`serial`].
pub const SERIAL_LEN: usize = 26;
/// The AT32F403A's 96-bit unique ID (three words), as on the STM32F1.
pub const UID_ADDR: u32 = 0x1FFF_F7E8;

const fn utf16_padded<const N: usize>(s: &[u8]) -> [u8; N] {
    let mut d = [0u8; N];
    d[0] = N as u8;
    d[1] = 0x03;
    let mut i = 0;
    while i < s.len() {
        d[2 + 2 * i] = s[i];
        i += 1;
    }
    d
}

/// The serial string as stock builds it (0x08016E88, Artery's `Get_SerialNum`): 12 upper-case hex digits, the
/// 8 of `uid[0] + uid[2]` then the top 4 of `uid[1]`. Stock's placeholder ("KD32" and NULs) stays if the sum is 0.
pub fn serial(uid: [u32; 3]) -> [u8; SERIAL_LEN] {
    let mut d = [0u8; SERIAL_LEN];
    d[0] = SERIAL_LEN as u8;
    d[1] = 0x03;
    for (i, c) in b"KD32".iter().enumerate() {
        d[2 + 2 * i] = *c;
    }
    let s0 = uid[0].wrapping_add(uid[2]);
    if s0 != 0 {
        hex_utf16(s0, &mut d[2..18]);
        hex_utf16(uid[1], &mut d[18..26]);
    }
    d
}

fn hex_utf16(mut v: u32, out: &mut [u8]) {
    for pair in out.chunks_mut(2) {
        let n = (v >> 28) as u8;
        pair[0] = if n < 10 { b'0' + n } else { b'A' + n - 10 };
        pair[1] = 0;
        v <<= 4;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lengths_agree() {
        assert_eq!(u16::from_le_bytes([CONFIG[2], CONFIG[3]]) as usize, CONFIG.len());
        assert_eq!(CONFIG[HID_OFFSET + 1], 0x21);
        assert_eq!(u16::from_le_bytes([CONFIG[HID_OFFSET + 7], CONFIG[HID_OFFSET + 8]]) as usize, REPORT.len());
        assert_eq!(u16::from_le_bytes([DEVICE[8], DEVICE[9]]), VID);
        assert_eq!(u16::from_le_bytes([DEVICE[10], DEVICE[11]]), PID);
        assert_eq!(DEVICE[7], 64);
        assert_eq!(*REPORT.last().unwrap(), 0xC0);
        // Each endpoint: 64 bytes.
        assert_eq!(&CONFIG[31..33], &[0x40, 0]);
        assert_eq!(&CONFIG[38..40], &[0x40, 0]);
    }

    /// Report 0xF0: 63 bytes each way (input usage 7, output usage 6), so 64 with the ID.
    #[test]
    fn report_f0_is_63_bytes_each_way() {
        let f0: Vec<usize> = REPORT.windows(2).enumerate().filter(|(_, w)| w == &[0x85, 0xF0]).map(|(i, _)| i).collect();
        assert_eq!(f0.len(), 2);
        for i in f0 {
            assert_eq!(&REPORT[i + 9..i + 13], &[0x75, 0x08, 0x95, 0x3F]);
        }
    }

    #[test]
    fn strings() {
        assert_eq!(&MANUFACTURER[..16], &[36, 3, b'U', 0, b'S', 0, b'B', 0, b'H', 0, b'I', 0, b'D', 0, b' ', 0]);
        assert!(MANUFACTURER[16..].iter().all(|&b| b == 0));
        assert_eq!(PRODUCT[0], 30);
        assert_eq!(PRODUCT[2], b'C');
        let s = serial([0x1234_5678, 0x9ABC_DEF0, 0x1111_1111]);
        let text: Vec<u8> = s[2..].chunks(2).map(|c| c[0]).collect();
        assert_eq!(&text, b"234567899ABC");
        let z = serial([0, 5, 0]);
        assert_eq!(&z[2..10], &[b'K', 0, b'D', 0, b'3', 0, b'2', 0]);
    }
}
