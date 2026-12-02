//! Drawing for a landscape screen (the RM-08's 320 x 240): a list at the left as wide as the RT-950's screen, so
//! every row's name and value fit as they do there, and the selected row's detail (its help and menu path) in a
//! column at the right. Only landscape code calls these; every one is generic or `#[inline(always)]`, so the
//! RT-950's build has none of it.

use super::groups::Help;
use super::shared::*;
use crate::App;
use ferrite_ui::assets::*;
use ferrite_ui::font4::Font4;
use ferrite_ui::gfx::*;
use ferrite_ui::panel::{Panel, W};
use ferrite_ui::widgets::{self as w, Row};

/// The list's width: the RT-950's screen, so a row has the room it has there.
pub(crate) const LIST_W: i32 = 240;
/// The detail column: from here to the screen's right edge, 8 px in.
pub(crate) const SIDE_X: i32 = LIST_W + 8;
pub(crate) const SIDE_W: i32 = W - SIDE_X - 6;
/// The content area: under the status bar to the hint bar.
pub(crate) const TOP: i32 = w::SBAR_H + 2;
pub(crate) const BOTTOM: i32 = w::HINT_Y;

/// A list row as [`w::list_row`] draws it, in the list's column (x 0 to `wd`): number, name with the not-default
/// dot, value at the right; the selected row blue.
#[inline(always)]
pub(crate) fn row(lcd: &mut impl Panel, y: i32, h: i32, wd: i32, r: &Row, big: bool) {
    row_at(lcd, 0, y, h, wd, r, big);
}

/// [`row`] in a column from x0.
#[allow(clippy::too_many_arguments)]
#[inline(always)]
pub(crate) fn row_at(lcd: &mut impl Panel, x0: i32, y: i32, h: i32, wd: i32, r: &Row, big: bool) {
    ferrite_ui::canvas::banded(lcd, x0, y, wd, h, BG, |lcd| {
        // the column's own coordinates: x from x0, the value against x0 + wd - 8
        let wd = x0 + wd;
        let bg = if r.selected { BLUE } else { BG };
        let (fg, sub) = if r.selected { (BLUE_FG, BLUE_FG) } else { (if r.grey { DIM } else { TEXT }, SUB) };
        let nf: &'static Font4 = if big { &UI_14 } else { &UI_12 };
        let base = if big { y + h / 2 + 6 } else { y + h / 2 + 5 };
        lcd.fill(x0, y, wd - x0, h, bg);
        let x = if let Some(n) = r.num {
            w::field(lcd, x0, 25, y, y + h, base, &[b'0' + n % 10], &w::st(nf, sub, bg, Align::Center));
            x0 + 25
        } else {
            x0 + 8
        };
        let name = w::fit(r.name, nf, wd - 8 - x - if r.value.is_empty() { 8 } else { 40 });
        let nw = lcd.text4_rows(x, base, name, nf, fg, bg, y, y + h);
        let x = x + nw;
        let value = w::fit(r.value, nf, wd - 8 - x - if r.dot { 18 } else { 8 });
        let vw = text4_width(value, nf);
        if r.dot {
            lcd.fill_r(x + 4, base - 7, 6, 6, 3, if r.selected { BLUE_FG } else { AMBER });
        }
        lcd.text4_rows(wd - 8 - vw, base, value, nf, sub, bg, y, y + h);
    });
}

/// The detail column's help (MENU-15 at the side): the path on top in SUB, the help wrapped under it, from `y`
/// to the hint bar, with a rule at its left.
#[inline(always)]
pub(crate) fn side_help(lcd: &mut impl Panel, y: i32, text: &[u8], path: &[u8]) {
    ferrite_ui::canvas::banded(lcd, LIST_W, y, W - LIST_W, BOTTOM - y, BG, |lcd| {
        lcd.fill(LIST_W + 2, y + 2, 1, BOTTOM - y - 6, LINE);
        let mut base = y + 14;
        if !path.is_empty() {
            // "MENU 0 7 1 2": MENU over the digits when it doesn't fit on one line
            if text4_width(path, &UI_12) <= SIDE_W {
                lcd.text4(SIDE_X, base, path, &UI_12, SUB, BG);
            } else if let Some(sp) = path.iter().position(|&c| c == b' ') {
                lcd.text4(SIDE_X, base, &path[..sp], &UI_12, SUB, BG);
                base += 15;
                lcd.text4(SIDE_X, base, w::fit(&path[sp + 1..], &UI_12, SIDE_W), &UI_12, SUB, BG);
            }
            base += 21;
        }
        w::wrap(lcd, SIDE_X, SIDE_W, base - 13, BOTTOM - 2, base, 15, text, &UI_12, TEXT, BG);
    });
}

impl App {
    /// [`App::menu_row`] in the list's column.
    #[inline(always)]
    pub(crate) fn land_row(&mut self, lcd: &mut impl Panel, i: usize, y: i32, h: i32, r: &Row, big: bool) {
        if self.dirty(R_ROW + i, Mix::new().h(&r.num).h(&r.name).h(&r.value).h(&r.dot).h(&r.selected).h(&r.grey).get()) {
            row(lcd, y, h, LIST_W, r, big);
        }
    }

    /// [`App::list_row`] in a column from x0, `wd` wide.
    #[allow(clippy::too_many_arguments)]
    #[inline(always)]
    pub(crate) fn land_row_at(&mut self, lcd: &mut impl Panel, i: usize, x0: i32, wd: i32, y: i32, h: i32, r: &Row) {
        if self.dirty(R_ROW + i, Mix::new().h(&r.num).h(&r.name).h(&r.value).h(&r.dot).h(&r.selected).h(&r.grey).h(&y).get()) {
            row_at(lcd, x0, y, h, wd, r, false);
        }
    }

    /// [`App::row1`] (a list page's one-line row, 12 px) in the list's column, `h` tall from y.
    #[allow(clippy::too_many_arguments)]
    #[inline(always)]
    pub(crate) fn land_row1(&mut self, lcd: &mut impl Panel, i: usize, y: i32, h: i32, name: &[u8], value: &[u8], dot: bool, selected: bool, grey: bool) {
        let r = Row { num: None, name, value, dot, selected, grey };
        self.land_row(lcd, i, y, h, &r, false);
    }

    /// [`App::help_note`] in the detail column, from `y`.
    #[inline(always)]
    pub(crate) fn land_help(&mut self, lcd: &mut impl Panel, y: i32, help: Help, path: &[u8]) {
        let m = match help {
            Help::Note(t) => Mix::new().h(&1u8).h(&t.map_or(0xFFFF, |t| t.0)),
            Help::Why(w) => Mix::new().h(&2u8).h(w),
        };
        if self.dirty(R_HELP, m.h(&path).h(&y).get()) {
            side_help(lcd, y, help.load().as_bytes(), path);
        }
    }

    /// [`App::land_help`] with a text of the screen's own.
    #[inline(always)]
    pub(crate) fn land_help_text(&mut self, lcd: &mut impl Panel, y: i32, text: &[u8], path: &[u8]) {
        if self.dirty(R_HELP, Mix::new().h(&text).h(&path).h(&y).get()) {
            side_help(lcd, y, text, path);
        }
    }
}

/// A label + value row in a column from x, `wd` wide (the Status page's style, [`w::KV_STATUS`]): the label in SUB
/// at the left, the value against the right in `vc`, a line under; white on blue when selected. The value is fitted
/// to the room the label leaves.
#[allow(clippy::too_many_arguments)]
#[inline(always)]
pub(crate) fn kv_in(lcd: &mut impl Panel, x: i32, wd: i32, y: i32, h: i32, label: &[u8], value: &[u8], vc: u16, sel: bool) {
    ferrite_ui::canvas::banded(lcd, x, y, wd, h, BG, |lcd| {
        let bg = if sel { BLUE } else { BG };
        let (lc, vc) = if sel { (BLUE_FG, BLUE_FG) } else { (SUB, vc) };
        lcd.fill(x, y, wd, h - 1, bg);
        let base = y + h / 2 + 5;
        let lw = lcd.text4_rows(x + 6, base, w::fit(label, &UI_12, wd - 12), &UI_12, lc, bg, y, y + h - 1);
        let v = w::fit(value, &UI_12, wd - 12 - lw - 8);
        lcd.text4_rows(x + wd - 6 - text4_width(v, &UI_12), base, v, &UI_12, vc, bg, y, y + h - 1);
        lcd.fill(x, y + h - 1, wd, 1, LINE);
    });
}

/// A choice in a rounded box from x, `wd` wide: name at the left, a note at the right; the chosen one blue-edged
/// (setup's choices, in a column).
#[allow(clippy::too_many_arguments)]
#[inline(always)]
pub(crate) fn choice_in(lcd: &mut impl Panel, x: i32, wd: i32, y: i32, h: i32, name: &[u8], note: &[u8], sel: bool) {
    let (bg, edge) = if sel { (FOCUS, BLUE) } else { (BG, LINE) };
    ferrite_ui::canvas::banded(lcd, x, y - 1, wd, h + 2, BG, |lcd| {
        lcd.fill_r(x, y, wd, h, 1, bg);
        lcd.frame_r(x, y, wd, h, 1, edge);
        let base = y + h / 2 + 5;
        let nw = lcd.text4_rows(x + 7, base, w::fit(name, &UI_12, wd - 14), &UI_12, TEXT, bg, y + 1, y + h - 1);
        let n = w::fit(note, &UI_12, wd - 14 - nw - 8);
        lcd.text4_rows(x + wd - 7 - text4_width(n, &UI_12), base, n, &UI_12, SUB, bg, y + 1, y + h - 1);
    });
}

/// [`kv_in`]'s row in a column, on two lines when label and value don't fit on one: the label, then the value
/// under it against the right. Returns the row's height: `h`, or `h2` on two lines.
#[allow(clippy::too_many_arguments)]
#[inline(always)]
pub(crate) fn kv2_in(lcd: &mut impl Panel, x: i32, wd: i32, y: i32, h: i32, h2: i32, label: &[u8], value: &[u8], vc: u16) -> i32 {
    let one = text4_width(label, &UI_12) + 8 + text4_width(value, &UI_12) <= wd - 12;
    if one {
        kv_in(lcd, x, wd, y, h, label, value, vc, false);
        return h;
    }
    ferrite_ui::canvas::banded(lcd, x, y, wd, h2, BG, |lcd| {
        // each line kept to its own rows, so the second never paints over the first's descenders
        let (base, mid) = (y + h / 2 + 5, y + h - 1);
        lcd.text4_rows(x + 6, base, w::fit(label, &UI_12, wd - 12), &UI_12, SUB, BG, y, mid);
        let v = w::fit(value, &UI_12, wd - 12);
        lcd.text4_rows(x + wd - 6 - text4_width(v, &UI_12), base + h2 - h, v, &UI_12, vc, BG, mid, y + h2 - 1);
        lcd.fill(x, y + h2 - 1, wd, 1, LINE);
    });
    h2
}

impl App {
    /// A table without a selection ([`App::table`]) in a column from x, `wd` wide: each row on one line, `h` tall, or
    /// on two, `h2`, when its value doesn't fit beside its label. Returns where the next row would start.
    #[allow(clippy::too_many_arguments)]
    #[inline(always)]
    pub(crate) fn table_in<C>(&mut self, lcd: &mut impl Panel, t: &super::table::Table<C>, live: &ferrite_core::msg::LiveAll, dev: &ferrite_core::msg::Device, cx: &C, x: i32, wd: i32, h2: i32) -> i32 {
        let mut b = ferrite_ui::text::Buf::<40>::new();
        let mut y = t.y as i32;
        for (i, (label, f)) in t.rows.iter().enumerate() {
            b.clear();
            let c = f(&super::table::Ctx { app: self, live, dev, x: cx }, &mut b);
            let key = Mix::new().h(&label).h(&b.as_bytes()).h(&c).h(&y).get();
            if self.dirty(R_ROW + i, key) {
                y += kv2_in(lcd, x, wd, y, t.h as i32, h2, label.as_bytes(), b.as_bytes(), c);
            } else {
                let one = text4_width(label.as_bytes(), &UI_12) + 8 + text4_width(b.as_bytes(), &UI_12) <= wd - 12;
                y += if one { t.h as i32 } else { h2 };
            }
        }
        // rows that end higher than last time clear what the old ones left below (DISP-31)
        let was = self.drawn.table_end as i32;
        if was > y {
            lcd.fill(x, y, wd, was.min(BOTTOM) - y, BG);
        }
        self.drawn.table_end = y as i16;
        y
    }
}

/// A note in a SURFACE box in a column from x, `wd` wide, from y to the hint bar at most: the text wrapped.
#[inline(always)]
pub(crate) fn note_in(lcd: &mut impl Panel, x: i32, wd: i32, y: i32, text: &[u8]) {
    ferrite_ui::canvas::banded(lcd, x, y, wd, BOTTOM - 2 - y, BG, |lcd| {
        lcd.fill_r(x, y, wd, BOTTOM - 2 - y, 2, SURFACE);
        w::wrap(lcd, x + 6, wd - 12, y + 3, BOTTOM - 5, y + 16, 14, text, &UI_12, TEXT, SURFACE);
    });
}
