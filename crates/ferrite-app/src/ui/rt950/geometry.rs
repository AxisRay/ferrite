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
