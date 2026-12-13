//! The RT-950 Pro's UI (`ui-rt950`)'s numbers for the screens whose drawing differs from the other UIs' only in them (ui/UI-LAYERS.md):
//! one module per screen, each the same names in every UI's file. Shared code reads them as
//! `crate::screens::geometry::<screen>::NAME`.
#![allow(dead_code)] // (a UI's file holds every screen's numbers; a build reads its own UI's)


/// screens/permit.rs
pub(crate) mod permit {
    #[allow(unused_imports)]
    use crate::screens::permit::*;
    #[allow(unused_imports)]
    use ferrite_ui::{fonts::*, panel::{H, W}, widgets as w};

    /// The first row's top and each row's height. (The RM-08's short screen: the lines closer, 21 px rows, and the
    /// total on the last line above the hints; "Never sent on air." has no room there.)
    pub(crate) const ROW_Y: i32 = 78;
    pub(crate) const ROW_H: i32 = 26;
    /// The text lines: the state (y, bottom, baseline), the column heads, the total, the note under it.
    pub(crate) const STATE_Y: (i32, i32, i32) = (30, 48, 43);
    pub(crate) const HEAD_Y: (i32, i32, i32) = (54, 72, 67);
    pub(crate) const TOTAL_Y: (i32, i32, i32) = (240, 258, 253);
    pub(crate) const NOTE: bool = true;
    /// A row's text baseline below its top.
    pub(crate) const ROW_BASE: i32 = 16;
    /// A row's field height (the RM-08's 16 px text needs all but a row of its 21).
    pub(crate) const ROW_FH: i32 = ROW_H - 4;
}

/// screens/forms.rs
pub(crate) mod forms {
    #[allow(unused_imports)]
    use crate::screens::forms::*;
    #[allow(unused_imports)]
    use ferrite_ui::{fonts::*, panel::{H, W}, widgets as w};

    /// The editor head's rows (top, bottom, baseline) and the head's left edge; the head's width bounds (the RM-08's
    /// 16 px: "VFO · Airband" is 130 px).
    pub(crate) const EH: (i32, i32, i32, i32) = (21, 39, 35, 26);
    pub(crate) const HC: (i32, i32) = (66, 94);

    /// How much further left the entry head's badge sits (the 16 px head is wider).
    pub(crate) const BADGE_DX: i32 = 0;

    /// The entry head's badge's top.
    pub(crate) const BADGE_Y: i32 = 23;

    /// Room after the entry head's text before its field.
    pub(crate) const HEAD_PAD: i32 = 0;

    /// A field's value line one row higher in 16 px text.
    pub(crate) const VALUE_UP: i32 = 0;

    /// The keypad's columns: 3 x 4 on the portrait screen, 4 x 3 on the landscape one.
    pub(crate) const KEY_COLS: i32 = 3;

    /// The keypad's keys in drawing order, row by row.
    pub(crate) const KEY_ORDER: [u8; 12] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 0, 11];
}

/// screens/qmenu.rs
pub(crate) mod qmenu {
    #[allow(unused_imports)]
    use crate::screens::qmenu::*;
    #[allow(unused_imports)]
    use ferrite_ui::{fonts::*, panel::{H, W}, widgets as w};

    pub(crate) const NAME_X: i32 = BOX.0 + 56;
    /// The state's width: "auto" (GPS-1) the widest.
    pub(crate) const VAL_W: i32 = 30;
}

/// screens/table.rs
pub(crate) mod table {
    #[allow(unused_imports)]
    use crate::screens::table::*;
    #[allow(unused_imports)]
    use ferrite_ui::{fonts::*, panel::{H, W}, widgets as w};

    /// Rows a scrolled table keeps below the selected one (the landscape list one more).
    pub(crate) const SCROLL_AHEAD: usize = 0;
}

/// screens/layouts.rs
pub(crate) mod layouts {
    #[allow(unused_imports)]
    use crate::screens::layouts::*;
    #[allow(unused_imports)]
    use ferrite_ui::{fonts::*, panel::{H, W}, widgets as w};

    /// The S reading's width at the right of the single layout's meter scale ("+60" in Ferrite Large's text).
    pub(crate) const S_SW: i32 = 26;
}

/// screens/lists.rs
pub(crate) mod lists {
    #[allow(unused_imports)]
    use crate::screens::lists::*;
    #[allow(unused_imports)]
    use ferrite_ui::{fonts::*, panel::{H, W}, widgets as w};

    /// Rows start under the header's line (Ferrite Large's header is 25 rows, for its bigger text).
    pub(crate) const LIST_Y: i32 = 41;
    /// Two-line rows: 32 px, eight on a page (the AprsHeard mock-up); the RM-08's 16 px lines, 42 px, four.
    pub(crate) const ROW2_H: i32 = 32; // (42: four under the RM-08's taller bars)
    /// Compact two-line rows ([`Row2::compact`]): 25 px, the title in the 12 px bold font; ten on a page (APRS-59).
    /// The RM-08's text is never under 16 px: its compact rows are its normal ones.
    pub(crate) const ROW2C_H: i32 = 25;
    /// One-line rows: 23 px; nine on a page above a help box, eleven without one.
    pub(crate) const ROW1_H: i32 = 23;
    /// The tag column: wide enough for "iGate", "Pager" and "Selcall".
    pub(crate) const TAG_W: i32 = 46;

    /// A two-line row's metrics, normal and compact ([`crate::screens::lists::Row2`]).
    pub(crate) static GEO: [Geo; 2] = [
            Geo { h: ROW2_H, tag: (4, 15, 16, 5, 18), arrow: 12, base: 17, rows: (1, 21), sub: (29, 18) },
            Geo { h: ROW2C_H, tag: (0, 13, 10, 1, 12), arrow: 6, base: 10, rows: (0, 13), sub: (22, 13) },
        ];
}

/// screens/zones.rs
pub(crate) mod zones {
    pub(crate) const PV_R: i32 = W - 8;
    /// The preview's footer line, down to the hint bar.
    const PV_FOOT_H: i32 = 20;
    #[allow(unused_imports)]
    use crate::screens::zones::*;
    use crate::screens::lists::LIST_Y;
    #[allow(unused_imports)]
    use ferrite_ui::{fonts::*, panel::{H, W}, widgets as w};

    pub(crate) const ZROWS: u16 = ((w::HINT_Y - PV_FOOT_H - PV_ROWS as i32 * PV_ROW_H - PV_HEAD_H - LIST_Y) / ZROW_H) as u16;
    /// A landscape screen (the RM-08's): the list in a column at the left, seven 24 px rows; the preview beside it.
    /// The list's row height and width.
    pub(crate) const ZH: i32 = ZROW_H;
    /// (The RM-08's 16 px: 206, "Repeaters" whole beside its chips; the preview narrower.)
    pub(crate) const ZW: i32 = W;
    /// The preview's column: x from PV_X, its text from PV_X + 8 to PV_R.
    pub(crate) const PV_X: i32 = 0;
    /// The preview panel: from under the list (y 188) to the hint bar.
    pub(crate) const PV_Y: i32 = LIST_Y + ZROWS as i32 * ZROW_H;
    /// (Three on the RM-08: its 16 px rows are taller.)
    pub(crate) const PV_ROWS: usize = 4;
    /// A previewed channel's row: one line, or two on a landscape screen (the name, then the place and frequency).
    pub(crate) const PV_ROW_H: i32 = 18;
    /// The zone editor's rows on a landscape screen: 22 px, 21 under the RM-08's taller list header (its eight rows
    /// above the hint bar).
    pub(crate) const ZE_H: i32 = 22;
}

/// screens/status.rs
pub(crate) mod status {
    #[allow(unused_imports)]
    use crate::screens::status::*;
    #[allow(unused_imports)]
    use ferrite_ui::{fonts::*, panel::{H, W}, widgets as w};

    /// The status page's row height (the 16 px rows a little closer, so all of them fit).
    pub(crate) const ROW_H: i16 = 18;

    /// The supply's warning levels without their words (the 16 px row: "11.7 / 10.6 V").
    pub(crate) const SHORT_LEVELS: bool = false;
}

/// screens/shared.rs
pub(crate) mod shared {
    #[allow(unused_imports)]
    use crate::screens::shared::*;
    #[allow(unused_imports)]
    use ferrite_ui::{fonts::*, panel::{H, W}, widgets as w};

    /// A message box's text: its first baseline and the step between lines.
    pub(crate) const MSG_LINE: (i32, i32) = (140, 15);

    /// A message box's 16 px text: one line centred when it fits, else cut to the whole lines above the hints.
    pub(crate) const MSG_FIT: bool = false;
}
