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
};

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
}
