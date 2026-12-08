//! The text fonts by role, and the bars' metrics that follow from them: the one place a build picks its text size.
//!
//! Screens draw text in a role ([`BODY`], [`BODY_B`], [`MENU`], [`TITLE`]), not a named size, and lay out the bars
//! from the metrics here. The normal build maps the roles to the 12, 14 and 15 px fonts (`assets.rs`); the Large
//! edition (the `ui-large` feature, its own firmware image) maps them to 16, 18 and 20 px ones (`assets_large.rs`)
//! and makes the bars taller. The roles are plain re-exports and the metrics constants, so the normal image is the
//! same bytes as before the roles. The digit and name fonts are the same in both.
//!
//! Code that must lay out differently in the Large edition reads [`LARGE`] (a constant: the other branch is
//! dropped), the way the short screen reads `widgets::SHORT`.

#[cfg(not(feature = "ui-large"))]
mod pick {
    pub use crate::assets::{UI_12 as BODY, UI_12B as BODY_B, UI_14 as MENU, UI_15B as TITLE};
    pub const LARGE: bool = false;
    pub const SBAR_H: i32 = 20;
    pub const SBAR_BASE: i32 = 14;
    pub const HINT_H: i32 = 20;
    pub const HINT_BASE: i32 = 15;
    pub const BODY_LINE: i32 = 17;
    pub const BODY_ASC: i32 = 13;
    pub const BODY_ADV: i32 = 7;
    pub const BODY_STEP: i32 = 15;
    pub const MENU_ASC: i32 = 15;
    pub const BODY_MID: i32 = 5;
    pub const MENU_MID: i32 = 6;
}

#[cfg(feature = "ui-large")]
#[path = "assets_large.rs"]
mod large;

#[cfg(feature = "ui-large")]
mod pick {
    pub use super::large::{UI_16 as BODY, UI_16B as BODY_B, UI_18 as MENU, UI_20B as TITLE};
    pub const LARGE: bool = true;
    pub const SBAR_H: i32 = 24;
    pub const SBAR_BASE: i32 = 17;
    pub const HINT_H: i32 = 24;
    pub const HINT_BASE: i32 = 18;
    pub const BODY_LINE: i32 = 22;
    pub const BODY_ASC: i32 = 17;
    pub const BODY_ADV: i32 = 10;
    pub const BODY_STEP: i32 = 19;
    pub const MENU_ASC: i32 = 19;
    pub const BODY_MID: i32 = 6;
    pub const MENU_MID: i32 = 7;
}

/// The text fonts by role. BODY: labels, lists, values, the bars. BODY_B: emphasis (keys in hints, the clock, tags).
/// MENU: the menus' rows (MENU 0). TITLE: headings (setup pages, alerts, popups).
pub use pick::{BODY, BODY_B, MENU, TITLE};

/// The Large edition (`ui-large`): bigger text, taller bars, tiles with fewer details.
pub const LARGE: bool = pick::LARGE;
/// The status bar's height, its rule in the last row (rows 0-19 in the normal build).
pub const SBAR_H: i32 = pick::SBAR_H;
/// The status bar's text baseline.
pub const SBAR_BASE: i32 = pick::SBAR_BASE;
/// The hint bar's height: the bottom rows of the screen, the rule in its first.
pub const HINT_H: i32 = pick::HINT_H;
/// The hint bar's (and a toast's) text baseline below its top.
pub const HINT_BASE: i32 = pick::HINT_BASE;
/// [`BODY`]'s line height and ascent (its `line_h` and `ascent`, as constants for layout).
pub const BODY_LINE: i32 = pick::BODY_LINE;
pub const BODY_ASC: i32 = pick::BODY_ASC;
/// [`BODY`]'s advance (it is monospaced): a column of n characters is n * BODY_ADV wide.
pub const BODY_ADV: i32 = pick::BODY_ADV;
/// The baseline step from one wrapped [`BODY`] line to the next.
pub const BODY_STEP: i32 = pick::BODY_STEP;
/// [`MENU`]'s ascent.
pub const MENU_ASC: i32 = pick::MENU_ASC;
/// From a row's middle to the baseline that centres [`BODY`]'s capitals (half the cap height), and [`MENU`]'s.
pub const BODY_MID: i32 = pick::BODY_MID;
pub const MENU_MID: i32 = pick::MENU_MID;

// The text's descenders stay inside each bar.
const _: () = assert!(SBAR_BASE + 3 < SBAR_H && HINT_BASE + 3 < HINT_H);

#[cfg(test)]
mod tests {
    use super::*;

    /// The constants are the fonts' own metrics.
    #[test]
    fn metrics_match_the_fonts() {
        assert_eq!((BODY.line_h as i32, BODY.ascent as i32), (BODY_LINE, BODY_ASC));
        assert_eq!(MENU.ascent as i32, MENU_ASC);
        assert_eq!(crate::gfx::text4_width(b"M", &BODY), BODY_ADV);
        assert_eq!(crate::gfx::text4_width(b"0123456789", &BODY), 10 * BODY_ADV);
    }
}
