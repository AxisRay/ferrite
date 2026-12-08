//! Drawing for a landscape screen (the RM-08's 320 x 240): a list at the left as wide as the RT-950's screen, so
//! every row's name and value fit as they do there, and the selected row's detail (its help and menu path) in a
//! column at the right. Only landscape code calls these; every one is generic or `#[inline(always)]`, so the
//! RT-950's build has none of it.

use super::groups::Help;
use super::shared::*;
use crate::App;
use ferrite_ui::assets::{UI_12, UI_14, UI_16, UI_16B, UI_18B};
use ferrite_ui::fonts::*;
use ferrite_ui::font4::Font4;
use ferrite_ui::gfx::*;
use ferrite_ui::panel::{Panel, W};
use ferrite_ui::text::Buf;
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
        let nf: &'static Font4 = if big { &MENU } else { &BODY };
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
            if text4_width(path, &BODY) <= SIDE_W {
                lcd.text4(SIDE_X, base, path, &BODY, SUB, BG);
            } else if let Some(sp) = path.iter().position(|&c| c == b' ') {
                lcd.text4(SIDE_X, base, &path[..sp], &BODY, SUB, BG);
                base += 15;
                lcd.text4(SIDE_X, base, w::fit(&path[sp + 1..], &BODY, SIDE_W), &BODY, SUB, BG);
            }
            base += 21;
        }
        w::wrap(lcd, SIDE_X, SIDE_W, base - 13, BOTTOM - 2, base, 15, text, &BODY, TEXT, BG);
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
        let lw = lcd.text4_rows(x + 6, base, w::fit(label, &BODY, wd - 12), &BODY, lc, bg, y, y + h - 1);
        let v = w::fit(value, &BODY, wd - 12 - lw - 8);
        lcd.text4_rows(x + wd - 6 - text4_width(v, &BODY), base, v, &BODY, vc, bg, y, y + h - 1);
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
        let nw = lcd.text4_rows(x + 7, base, w::fit(name, &BODY, wd - 14), &BODY, TEXT, bg, y + 1, y + h - 1);
        let n = w::fit(note, &BODY, wd - 14 - nw - 8);
        lcd.text4_rows(x + wd - 7 - text4_width(n, &BODY), base, n, &BODY, SUB, bg, y + 1, y + h - 1);
    });
}

/// [`kv_in`]'s row in a column, on two lines when label and value don't fit on one: the label, then the value
/// under it against the right. Returns the row's height: `h`, or `h2` on two lines.
#[allow(clippy::too_many_arguments)]
#[inline(always)]
pub(crate) fn kv2_in(lcd: &mut impl Panel, x: i32, wd: i32, y: i32, h: i32, h2: i32, label: &[u8], value: &[u8], vc: u16) -> i32 {
    let one = text4_width(label, &BODY) + 8 + text4_width(value, &BODY) <= wd - 12;
    if one {
        kv_in(lcd, x, wd, y, h, label, value, vc, false);
        return h;
    }
    ferrite_ui::canvas::banded(lcd, x, y, wd, h2, BG, |lcd| {
        // each line kept to its own rows, so the second never paints over the first's descenders
        let (base, mid) = (y + h / 2 + 5, y + h - 1);
        lcd.text4_rows(x + 6, base, w::fit(label, &BODY, wd - 12), &BODY, SUB, BG, y, mid);
        let v = w::fit(value, &BODY, wd - 12);
        lcd.text4_rows(x + wd - 6 - text4_width(v, &BODY), base + h2 - h, v, &BODY, vc, BG, mid, y + h2 - 1);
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
                let one = text4_width(label.as_bytes(), &BODY) + 8 + text4_width(b.as_bytes(), &BODY) <= wd - 12;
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
        w::wrap(lcd, x + 6, wd - 12, y + 3, BOTTOM - 5, y + 16, 14, text, &BODY, TEXT, SURFACE);
    });
}

// The RM-08's menus and settings lists (one pattern for all of them): six 33 px rows in 18 px bold, the value in
// 16 px at the right, the list scrolling one row at a time with the row after the selection in sight (the one before
// it going up), a scroll cue at the list's right edge; the help in the column beside it in the largest of 16, 14 and
// 12 px that holds it whole without breaking a word, its MENU number above it.

/// The menu list's width; its rows' height and how many show.
pub(crate) const M_LIST_W: i32 = 222;
pub(crate) const M_ROW_H: i32 = 33;
pub(crate) const M_ROWS: usize = 6;
/// The help column: from here to the screen's edge, 6 px in.
pub(crate) const M_SIDE_X: i32 = M_LIST_W + 8;
pub(crate) const M_SIDE_W: i32 = W - M_SIDE_X - 4;

/// The first row shown with `sel` selected of `n`, `shown` at a time: the selection is never in the last row
/// while a row follows it, nor in the first while one comes before (the list moves a row a step, and a list as long
/// as the page never moves).
#[inline(always)]
pub(crate) fn menu_top(sel: usize, n: usize, shown: usize) -> usize {
    if sel >= n {
        return 0; // nothing in the list selected (a header above it is)
    }
    (sel + 2).saturating_sub(shown).min(n.saturating_sub(shown))
}

/// The room a menu row's name and value share: from the number's column to the cue's.
const M_ROOM: i32 = M_LIST_W - 6 - 8 - M_NAME_X;
const M_NAME_X: i32 = 26;

/// A menu row's name and value as they fit: both (the value in 16 px, else 14 px); a short value whole beside the
/// name's start; else the whole name with the value's start where five characters fit, else the name alone. The value's font, and
/// whether the value isn't whole (the help column shows the selected row's).
#[inline(always)]
pub(crate) fn menu_fit<'a>(name: &'a [u8], value: &'a [u8], dot: bool) -> (&'a [u8], &'a [u8], &'static Font4, bool) {
    let room = M_ROOM - if dot { 14 } else { 0 };
    let nw = text4_width(name, &UI_18B);
    if value.is_empty() {
        return (w::fit(name, &UI_18B, room), value, &UI_16, false);
    }
    for f in [&UI_16, &UI_14] {
        if nw + 8 + text4_width(value, f) <= room {
            return (name, value, f, false);
        }
    }
    // a short value (a state: On, None, 12.5k, a callsign) whole beside the name's first eight characters or more
    let vw = text4_width(value, &UI_14);
    if vw <= 9 * 8 && room - vw - 8 >= 8 * 11 {
        return (w::fit(name, &UI_18B, room - vw - 8), value, &UI_14, false);
    }
    // the value's start where five characters of it fit beside the whole name (a greyed row's reason)
    if room - nw - 8 >= 5 * 8 {
        return (name, w::fit(value, &UI_14, room - nw - 8), &UI_14, true);
    }
    (w::fit(name, &UI_18B, room), b"", &UI_16, true)
}

/// A menu row as the RM-08 draws it: number, name (18 px bold), the not-default dot, the value at the right in 16 px
/// (14 px where that makes it fit; where neither does, the help column shows it); the selected row blue, a line under
/// the others.
#[inline(always)]
pub(crate) fn menu_row(lcd: &mut impl Panel, y: i32, h: i32, r: &Row) {
    ferrite_ui::canvas::banded(lcd, 0, y, M_LIST_W - 6, h, BG, |lcd| {
        const WD: i32 = M_LIST_W - 6;
        let bg = if r.selected { BLUE } else { BG };
        let (fg, sub) = if r.selected { (BLUE_FG, BLUE_FG) } else { (if r.grey { DIM } else { TEXT }, SUB) };
        lcd.fill(0, y, WD, h, bg);
        if !r.selected {
            lcd.fill(0, y + h - 1, WD, 1, LINE);
        }
        let base = y + h / 2 + 7;
        let (y0, y1) = (y + 1, y + h - 1);
        let x = match r.num {
            Some(n) => {
                w::field(lcd, 3, M_NAME_X - 4, y0, y1, base, &[b'0' + n % 10], &w::st(&UI_16, sub, bg, Align::Center));
                M_NAME_X
            }
            None => 10,
        };
        let (name, value, vf, _) = menu_fit(r.name, r.value, r.dot);
        let nw = lcd.text4_rows(x, base, name, &UI_18B, fg, bg, y0, y1);
        if r.dot {
            lcd.fill_r(x + nw + 5, base - 9, 7, 7, 3, if r.selected { BLUE_FG } else { AMBER });
        }
        let vw = text4_width(value, vf);
        lcd.text4_rows(WD - 8 - vw, base, value, vf, sub, bg, y0, y1);
    });
}

/// The help column: the MENU number on top (bold, MENU over the digits where it doesn't fit on one line), the help
/// under it wrapped in the largest font that holds it whole without breaking a word; a rule at its left.
#[inline(always)]
pub(crate) fn menu_side(lcd: &mut impl Panel, y: i32, text: &[u8], path: &[u8], value: &[u8]) {
    ferrite_ui::canvas::banded(lcd, M_LIST_W, y, W - M_LIST_W, BOTTOM - y, BG, |lcd| {
        lcd.fill(M_LIST_W + 1, y + 3, 1, BOTTOM - y - 6, LINE);
        let mut base = y + 17;
        if !path.is_empty() {
            if text4_width(path, &UI_16B) <= M_SIDE_W {
                lcd.text4(M_SIDE_X, base, path, &UI_16B, SUB, BG);
            } else if let Some(sp) = path.iter().position(|&c| c == b' ') {
                lcd.text4(M_SIDE_X, base, &path[..sp], &UI_16B, SUB, BG);
                base += 19;
                lcd.text4(M_SIDE_X, base, w::fit(&path[sp + 1..], &UI_16B, M_SIDE_W), &UI_16B, SUB, BG);
            }
            base += 26;
        }
        if !value.is_empty() {
            // the selected row's value, where the row had no room for it: three lines at most
            // (16 px bold where every word fits a line, else 14 px)
            let f: &'static Font4 = if word_lines(value, &UI_16B, M_SIDE_W).is_some_and(|n| n <= 3) { &UI_16B } else { &UI_14 };
            let n = w::wrap(lcd, M_SIDE_X, M_SIDE_W, base - 17, base - 17 + 3 * 19, base - 4, 19, value, f, TEXT, BG);
            base += 19 * n + 7;
        }
        let (f, step) = help_font(text, BOTTOM - 4 - (base - 13));
        w::wrap(lcd, M_SIDE_X, M_SIDE_W, base - f.ascent as i32 + 2, BOTTOM - 2, base, step, text, f, TEXT, BG);
    });
}

/// The largest help font (16, 14, 12 px) whose lines hold `text` in `h` rows of the help column with every word
/// whole; the 12 px one when none does.
#[inline(always)]
pub(crate) fn help_font(text: &[u8], h: i32) -> (&'static Font4, i32) {
    for (f, step) in [(&UI_16, 19), (&UI_14, 17)] {
        if let Some(n) = word_lines(text, f, M_SIDE_W) {
            if n * step <= h {
                return (f, step);
            }
        }
    }
    (&UI_12, 15)
}

/// The lines `text` wraps to at `wd` breaking only at spaces; None where a word is wider than the line.
pub(crate) fn word_lines(text: &[u8], f: &Font4, wd: i32) -> Option<i32> {
    let (mut n, mut line) = (0, 0);
    let space = text4_width(b" ", f);
    for word in text.split(|&c| c == b' ').filter(|w| !w.is_empty()) {
        let ww = text4_width(word, f);
        if ww > wd {
            return None;
        }
        if line > 0 && line + space + ww <= wd {
            line += space + ww;
        } else {
            n += 1;
            line = ww;
        }
    }
    Some(n)
}

/// One of a menu row's parts: number, name, value, the not-default dot, greyed.
pub(crate) type MenuItem = (Option<u8>, Buf<32>, Buf<24>, bool, bool);

impl App {
    /// The RM-08's menu list from `y`: [`M_ROWS`] of `n` rows (`shown` fewer under a header of the screen's own), the
    /// window around `sel`, each row drawn when what it shows changed; the scroll cue at the list's right edge.
    #[inline(always)]
    /// Returns the selected row's value where its row has no room for it (the help column shows it).
    pub(crate) fn menu_list(&mut self, lcd: &mut impl Panel, y: i32, shown: usize, n: usize, sel: usize, mut item: impl FnMut(&App, usize) -> MenuItem) -> Buf<24> {
        let top = menu_top(sel, n, shown);
        let mut gone = Buf::<24>::new();
        for j in 0..shown {
            let i = top + j;
            let ry = y + M_ROW_H * j as i32;
            if i >= n {
                if self.dirty(R_ROW + j, 1) {
                    lcd.fill(0, ry, M_LIST_W - 6, M_ROW_H, BG);
                }
                continue;
            }
            let (num, name, value, dot, grey) = item(self, i);
            if i == sel && menu_fit(name.as_bytes(), value.as_bytes(), dot).3 {
                gone = value;
            }
            let k = Mix::new().h(&(num, name, value)).h(&(dot, grey, i == sel)).get() | 2;
            if self.dirty(R_ROW + j, k) {
                let r = Row { num, name: name.as_bytes(), value: value.as_bytes(), dot, selected: i == sel, grey };
                menu_row(lcd, ry, M_ROW_H, &r);
            }
        }
        // the cue: a 3 px track down the list's right edge, its thumb where the page is
        let more = n > shown;
        if self.dirty(R_SCROLL, Mix::new().h(&(more, top, n)).h(&(shown, y)).get() | 1) {
            let (x, h) = (M_LIST_W - 4, M_ROW_H * shown as i32);
            lcd.fill(M_LIST_W - 6, y, 6, h, BG);
            if more {
                lcd.fill(x, y + 2, 2, h - 4, LINE);
                let th = ((h - 4) * shown as i32 / n as i32).max(12);
                let ty = y + 2 + (h - 4 - th) * top as i32 / (n - shown) as i32;
                lcd.fill(x - 1, ty, 3, th, SUB);
            }
        }
        gone
    }

    /// [`App::land_help`] in the RM-08's menu column.
    #[inline(always)]
    pub(crate) fn menu_help(&mut self, lcd: &mut impl Panel, y: i32, help: Help, path: &[u8], value: &[u8]) {
        let m = match help {
            Help::Note(t) => Mix::new().h(&1u8).h(&t.map_or(0xFFFF, |t| t.0)),
            Help::Why(w) => Mix::new().h(&2u8).h(w),
        };
        if self.dirty(R_HELP, m.h(&path).h(&y).h(&value).get()) {
            menu_side(lcd, y, help.load().as_bytes(), path, value);
        }
    }

    /// [`App::menu_help`] with a text of the screen's own.
    #[inline(always)]
    pub(crate) fn menu_help_text(&mut self, lcd: &mut impl Panel, y: i32, text: &[u8], path: &[u8], value: &[u8]) {
        if self.dirty(R_HELP, Mix::new().h(&text).h(&path).h(&y).h(&value).get()) {
            menu_side(lcd, y, text, path, value);
        }
    }
}

/// `s` as a menu row's name.
#[inline(always)]
pub(crate) fn nm(s: &[u8]) -> Buf<32> {
    Buf::from(&s[..s.len().min(32)])
}

/// `s` as a menu row's value.
#[inline(always)]
pub(crate) fn val(s: &[u8]) -> Buf<24> {
    Buf::from(&s[..s.len().min(24)])
}
