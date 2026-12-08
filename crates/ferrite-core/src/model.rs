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
    /// The radio on the link (1 = RT-950 Pro, 2 = RM-08): the last byte of the link's `HELLO` answer on every radio
    /// but the RT-950 Pro, whose answer ends at the lists generation as it always has (no byte there means id 1).
    pub id: u8,
    /// The model tag the stock bootloader and updater check, at image offsets 0x3E0 and 0x7E0.
    pub tag: [u8; 16],
    /// Where the stock bootloader starts the app: the image's first byte in MCU flash.
    pub app_base: u32,
    /// The end of the MCU's flash: 1 MB on the RT-950 Pro; 960 KB on the RM-08, whose size register says so, whose
    /// bootloader writes nothing at or past it, and where a read past it faults (bench, Dec 7, 2026).
    pub flash_end: u32,
    /// The MCU's DEBUG_IDCODE (the power-on self-test's MCU check, `chipid`): the RT-950 Pro's AT32F403AVGT7; the
    /// RM-08's reads 0x700544D8, an AT32F403A-family ID not in Artery's table (960 KB of flash; bench, Dec 7, 2026).
    pub mcu_pid: u32,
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
    flash_end: 0x0810_0000,
    mcu_pid: 0x7005_0344,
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
    flash_end: 0x080F_0000,
    mcu_pid: 0x7005_44D8,
    screen: (320, 240),
    madctl: 0x60,
    // Stock reads the supply on PA1 through a divider (analysis/pinmap.md); the thresholds are Ferrite's (Dec 1, 2026).
    supply: Supply::Fixed13v8 { amber_mv: 11_500, red_mv: 11_000 },
};

// The app starts inside the flash, which ends on a 64 KB boundary at most at 1 MB.
const _: () = assert!(MODEL.app_base < MODEL.flash_end && MODEL.flash_end <= 0x0810_0000 && MODEL.flash_end & 0xFFFF == 0);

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

/// Receive audio over the link (LINK-13.4: `AUDIO`, the cable's only): the RT-950 Pro's cable. The RM-08's link runs
/// over USB HID (one 57-byte report each 2 ms, ~28 KB/s, shared with every other answer) and its stream isn't sized
/// or tested there yet, so it isn't offered: no `AUDIO` cap in `HELLO`, `AUDIO` refused. A constant, so a check of it
/// folds away.
pub const LINK_AUDIO: bool = MODEL.id == 1;

/// The way back to stock over the link (`STOCK_RESTORE`, BACKUP-7): the RT-950 Pro's Ferrite writes the backup back
/// and resets into its bootloader. On the RM-08 a reset switches the radio off (its power hold drops), and Ferrite
/// started again would set up its storage over the restored data, so its way back is the restorer image over USB
/// instead (BACKUP-16): `STOCK_RESTORE` is refused there. A constant, so a check of it folds away.
pub const LINK_STOCK_RESTORE: bool = MODEL.id == 1;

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

/// A fixed supply's volts per count of the 12-bit PA1 reading, in microvolts. **A guess until a radio is measured**
/// (supply volts on a meter against the reading). Stock V0.14 reads PA1 as 8 bits (the 12-bit result >> 4, 0x08016DB0)
/// against seven thresholds it keeps from the RT-950's battery gauge (0x08009560; defaults 0x81 0x87 0x8E 0x93 0x98
/// 0xA0 at 0x0802FB65, with the SPI flash's 0xF200 bytes in their place when set). The only one Radtel changed for
/// the RM-08 is the top one, 0xBB to 0xE0 (224): taken as a mobile's usual over-voltage line, about 16 V, that is
/// 71.4 mV an 8-bit step, 4.5 mV a 12-bit count, and 13.8 V reads 3067 (8-bit 191), mid-scale where a divider for a
/// 13.8 V supply would put it. With the RT-950's divider (48.2 mV an 8-bit step) 13.8 V would be off the scale.
pub const SUPPLY_UV_PER_COUNT: u32 = 4_500;

/// A fixed supply in mV from the 12-bit PA1 reading ([`SUPPLY_UV_PER_COUNT`]), before the user trim.
pub const fn supply_mv(adc: u16) -> u16 {
    let mv = adc as u32 * SUPPLY_UV_PER_COUNT / 1000;
    if mv > u16::MAX as u32 { u16::MAX } else { mv as u16 }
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

    /// The supply's scale (a guess, `SUPPLY_UV_PER_COUNT`): 13.8 V mid-scale, stock's top threshold (8-bit 224) about
    /// 16 V, the whole 12-bit range under 20 V.
    #[test]
    fn supply_scale() {
        assert_eq!(supply_mv(3067), 13_801);
        assert_eq!(supply_mv(224 << 4), 16_128);
        assert!(supply_mv(4095) < 20_000);
        assert_eq!(supply_mv(0), 0);
    }
}
