//! The radio this build is for: the facts that differ between the radios Ferrite runs on, in one place.
//!
//! A build is for one radio. The `radio-rm08` feature (turned on only by the top-level binaries) picks the RM-08;
//! without it the build is for the RT-950 Pro. Code that needs one of these facts reads [`MODEL`]; it doesn't test
//! the feature itself. The radio feature may only be tested here, in `ferrite_ui::panel`, the firmware's `board/`,
//! the key maps and the screens' face modules (`ferrite-checks`: `radio_cfg_stays_in_its_places`).

/// One radio's fixed facts.
pub struct Model {
    /// The name people know it by.
    pub name: &'static str,
    /// A short lower-case name for paths: the simulator's output and golden folders.
    pub slug: &'static str,
    /// The radio on the link (1 = RT-950 Pro, 2 = RM-08). Not on the wire yet.
    pub id: u8,
    /// The model tag the stock bootloader and updater check, at image offsets 0x3E0 and 0x7E0.
    pub tag: [u8; 16],
    /// Where the stock bootloader starts the app: the image's first byte in MCU flash.
    pub app_base: u32,
    /// The screen, width x height in pixels as the radio is used.
    pub screen: (u16, u16),
    /// The ST7789's MADCTL byte for that orientation (stock's: 0xC0 portrait on the RT-950 Pro, 0x60 landscape on
    /// the RM-08).
    pub madctl: u8,
    /// What powers it: a battery (a percentage, a low warning, a transmit cut-off) or a fixed supply (volts).
    pub supply: Supply,
}

/// The RT-950 Pro: a 12 KB bootloader, a 240 x 320 portrait screen.
#[cfg(not(feature = "radio-rm08"))]
pub const MODEL: Model = Model {
    name: "RT-950 Pro",
    slug: "rt950",
    id: 1,
    tag: *b"RT-950      \0\0\0\0",
    app_base: 0x0800_3000,
    screen: (240, 320),
    madctl: 0xC0,
    supply: Supply::Battery2S,
};

/// The RM-08 (also sold as the BT-C8000): a 16 KB bootloader with its own USB stack, a 320 x 240 landscape screen
/// (stock V0.14, ~/Code/rm08/FINDINGS.md).
#[cfg(feature = "radio-rm08")]
pub const MODEL: Model = Model {
    name: "RM-08",
    slug: "rm08",
    id: 2,
    tag: *b"C8000       \0\0\0\0",
    app_base: 0x0800_4000,
    screen: (320, 240),
    madctl: 0x60,
    // Stock reads the supply on PA1 through a divider (analysis/pinmap.md); the thresholds are Ferrite's (Dec 1, 2026).
    supply: Supply::Fixed13v8 { amber_mv: 11_500, red_mv: 11_000 },
};

/// What powers a radio.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Supply {
    /// A 2S Li-ion pack (the RT-950 Pro): a percentage on the calibrated gauge ([`crate::battery`]), the low
    /// warning and the transmit cut-off.
    Battery2S,
    /// A 13.8 V supply (the RM-08, a mobile: a car, a power supply or a 12 V battery box): its volts, shown in the
    /// normal colour above `amber_mv`, amber at or below it, red under `red_mv`. No percentage, charge or cut-off.
    Fixed13v8 { amber_mv: u16, red_mv: u16 },
}

/// This radio runs on a fixed supply ([`Supply::Fixed13v8`]): volts where the RT-950 shows its battery. A constant,
/// so a check of it folds away.
pub const FIXED_SUPPLY: bool = matches!(MODEL.supply, Supply::Fixed13v8 { .. });

impl Supply {
    /// The supply's colour for `mv`: 0 normal, 1 amber, 2 red (a battery's is [`crate::battery::tier`]).
    #[inline(always)]
    pub const fn tier(self, mv: u16) -> u8 {
        match self {
            Supply::Fixed13v8 { red_mv, .. } if mv < red_mv => 2,
            Supply::Fixed13v8 { amber_mv, .. } if mv <= amber_mv => 1,
            _ => 0,
        }
    }
}

/// `mv` in tenths of a volt, rounded: 13.8 V is 138 (at most 254: 255 is "no reading" where it is kept in a byte).
#[inline(always)]
pub const fn decivolts(mv: u16) -> u8 {
    let d = (mv as u32 + 50) / 100;
    if d > 254 { 254 } else { d as u8 }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tag is 12 printable characters padded with spaces, then four zero bytes, as stock writes it.
    #[test]
    fn tag_is_stock_shaped() {
        assert!(MODEL.tag[..12].iter().all(|b| b.is_ascii_graphic() || *b == b' '));
        assert_eq!(MODEL.tag[12..], [0; 4]);
    }

    /// The app starts on a 4 KB boundary past the bootloader, inside the chip's 1 MB of flash.
    #[test]
    fn app_base_is_inside_flash() {
        assert_eq!(MODEL.app_base % 0x1000, 0);
        assert!((0x0800_1000..0x0810_0000).contains(&MODEL.app_base));
    }

    /// A fixed supply: normal above amber, amber at it and down to red, red under it; tenths of a volt round.
    #[test]
    fn supply_tiers() {
        let s = Supply::Fixed13v8 { amber_mv: 11_500, red_mv: 11_000 };
        assert_eq!([13_800, 11_501, 11_500, 11_000, 10_999].map(|mv| s.tier(mv)), [0, 0, 1, 1, 2]);
        assert_eq!(Supply::Battery2S.tier(5_000), 0);
        assert_eq!([decivolts(13_800), decivolts(11_449), decivolts(11_450), decivolts(60_000)], [138, 114, 115, 254]);
        assert_eq!(FIXED_SUPPLY, MODEL.id == 2);
    }
}
