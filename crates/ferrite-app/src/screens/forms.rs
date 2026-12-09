//! Drawing pieces the entry and editing screens share (group A): wrapped paragraphs, the slot line at the top
//! of an editor, a labelled field box with a cursor, a picker column, progress dashes and the multi-tap
//! keypad. Each paints its whole box, background included, so it can be redrawn alone (HOME-7); callers gate
//! them with `app.dirty(region, hash)`. Candidates for the common display library.

use super::shared::*;
use super::Cx;
use crate::chan::ChannelStore;
use crate::slot::{band_name, chan_label, mode_chip};
use crate::App;
use ferrite_ui::fonts::*;
use ferrite_ui::font4::Font4;
use ferrite_ui::gfx::*;
use ferrite_ui::panel::{Panel, H, W};
use ferrite_ui::text::Buf;
use ferrite_ui::widgets as w;

/// Text wrapped on words into `lines` lines of `lh` pixels from y (the box x..x+w, y..y+lines*lh, cleared to
/// bg). Returns the lines used.
pub(crate) fn para(lcd: &mut impl Panel, x: i32, y: i32, w_: i32, lines: i32, lh: i32, text: &[u8], f: &'static Font4, fg: u16, bg: u16) -> i32 {
    // in bands, so the old text never blanks before the new (DISP-25)
    let mut drawn = 0;
    ferrite_ui::canvas::banded(lcd, x, y, w_, lines * lh, bg, |lcd| {
        let (mut line, mut rest) = (0, text);
        while !rest.is_empty() && line < lines {
            let mut cut = rest.len();
            if let Some(nl) = rest.iter().position(|&c| c == b'\n') {
                cut = nl;
            }
            if text4_width(&rest[..cut], f) > w_ {
                let fits = |i: usize| text4_width(&rest[..i], f) <= w_;
                cut = (1..cut).rev().find(|&i| rest[i] == b' ' && fits(i)).unwrap_or_else(|| w::fit(rest, f, w_).len());
            }
            let base = y + line * lh + f.ascent as i32 + (lh - f.line_h as i32) / 2;
            lcd.text4_rows(x, base, &rest[..cut], f, fg, bg, y + line * lh, y + (line + 1) * lh);
            rest = &rest[cut..];
            rest = rest.strip_prefix(b" ").or_else(|| rest.strip_prefix(b"\n")).unwrap_or(rest);
            line += 1;
        }
        drawn = line;
    });
    drawn
}

impl App {
    /// The active slot at the top of an editor (MENU-13: whose setting this is): letter, VFO or channel and
    /// band, frequency, mode. Region R_TOP, rows 21-40.
    pub(crate) fn editor_head(&mut self, lcd: &mut impl Panel, _cx: &Cx<impl ChannelStore>) {
        let a = self.active;
        let sl = self.slots[a as usize];
        let mut head = Buf::<32>::new();
        if sl.on_channel() {
            chan_label(sl.ch.map_or(0, |c| c.num), &mut head);
        } else {
            head.push("VFO \u{b7} ".as_bytes());
            head.push(band_name(sl.freq()).as_bytes());
        }
        let mut m = Buf::<16>::new();
        mode_chip(sl.cfg(), &mut m);
        let f = sl.freq();
        if self.dirty(R_TOP, Mix::new().h(&a).h(&head).h(&m).h(&f).get()) {
            w::badge(lcd, EH.3 - 18, 23 - LARGE as i32 + w::TOP_DY, a, true, BG);
            w::field(lcd, EH.3 - 4, 4, EH.0, EH.1, EH.2, b"", const { &w::st(&BODY, SUB, BG, Align::Left) });
            // the frequency right after the head, whose width varies: "VFO · Airband" is 91 px (ferrite#144: a
            // fixed 66 cut it); "1300.000 00" still fits before the mode
            let fx = EH.3 + text4_width(head.as_bytes(), &BODY).clamp(HC.0, HC.1) + LARGE as i32 * 8;
            w::field(lcd, EH.3, fx - EH.3, EH.0, EH.1, EH.2, head.as_bytes(), const { &w::st(&BODY, SUB, BG, Align::Left) });
            let mut fb = [0u8; 16];
            let n = ferrite_core::freq::format(f, &mut fb);
            w::field(lcd, fx, W - 40 - fx, EH.0, EH.1, EH.2, &fb[..n], const { &w::st(&BODY_B, TEXT, BG, Align::Left) });
            w::field(lcd, W - 40, 32, EH.0, EH.1, EH.2, m.as_bytes(), const { &w::st(&BODY, SUB, BG, Align::Right) });
            lcd.fill(0, 40, W, 1, LINE);
        }
    }
}

/// The editor head's rows (top, bottom, baseline) and the head's left edge; the head's width bounds (the RM-08's
/// 16 px: "VFO · Airband" is 130 px).
const EH: (i32, i32, i32, i32) = if LARGE { (20 + w::TOP_DY, 40 + w::TOP_DY, 36 + w::TOP_DY, 30) } else { (21, 39, 35, 26) };
const HC: (i32, i32) = if LARGE { (90, 130) } else { (66, 94) };

/// A labelled box: small label, then the value in bold, a block cursor after it when typing; blue when
/// focused (the name and zone boxes of the channel editor, the callsign field). From 36 px tall the label
/// sits above the value (SetupCall), else beside it (HomeEditCh).
pub(crate) fn field_box(lcd: &mut impl Panel, x: i32, y: i32, w_: i32, h: i32, label: &[u8], value: &[u8], focused: bool, cursor: bool) {
    let (bg, border) = if focused { (FOCUS, BLUE) } else { (BG, LINE) };
    let lc = if focused { BLUE } else { SUB };
    ferrite_ui::canvas::banded(lcd, x, y, w_, h, BG, |lcd| {
        lcd.fill_r(x, y, w_, h, 2, bg);
        let two = h >= 36 && !label.is_empty();
        let (vx, vb) = if two {
            lcd.text4_rows(x + 8, y + 15, label, &BODY, lc, bg, y + 2, y + 18);
            (x + 8, y + h - 10)
        } else if label.is_empty() {
            (x + 8, y + h / 2 + BODY_MID)
        } else {
            (x + 14 + lcd.text4_rows(x + 8, y + h / 2 + BODY_MID, label, &BODY, lc, bg, y + 2, y + h - 2), y + h / 2 + BODY_MID)
        };
        let v = w::fit(value, &BODY_B, x + w_ - vx - if cursor { 14 } else { 4 });
        let vw = lcd.text4_rows(vx, vb, v, &BODY_B, TEXT, bg, vb - 15 - LARGE as i32, vb + 4);
        if cursor {
            lcd.fill(vx + vw + 1, vb - 12, 7, 15, TEXT);
        }
        lcd.frame_r(x, y, w_, h, 2, border);
    });
}

/// A picker column: the value list around the current one, `rows` tall, the current in the middle and
/// filled blue (the bigger editor, the tone picker). `text(i, buf)` writes value i; `n` values, wrapping.
pub(crate) fn picker(lcd: &mut impl Panel, x: i32, y: i32, w_: i32, rows: i32, rh: i32, cur: i32, n: i32, text: impl Fn(i32, &mut Buf<16>), bg: u16) {
    let mid = rows / 2;
    let mut b = Buf::<16>::new();
    for r in 0..rows {
        let ry = y + r * rh;
        let k = r - mid;
        let show = n > rows || (cur + k >= 0 && cur + k < n);
        if !show {
            lcd.fill(x, ry, w_, rh, bg);
            continue;
        }
        text((cur + k).rem_euclid(n), &mut b);
        let base = ry + rh / 2 + BODY_MID;
        if k == 0 {
            ferrite_ui::canvas::banded(lcd, x, ry, w_, rh, bg, |lcd| {
                lcd.fill_r(x, ry, w_, rh, 1, BLUE);
                w::field(lcd, x + 8, w_ - 16, ry + 1, ry + rh - 1, base, b.as_bytes(), const { &w::st(&BODY_B, BLUE_FG, BLUE, Align::Center) });
            });
        } else {
            let c = if k.abs() == 1 { TEXT } else { DIM };
            w::field(lcd, x, w_, ry, ry + rh, base, b.as_bytes(), &w::st(&BODY, c, bg, Align::Center));
        }
    }
}

/// The keypad legend for multi-tap: a 3 x 4 grid of keys, each with what it types (text entry, callsign).
/// `legend(k)` gives key k's characters (0-9); * and # get their labels.
pub(crate) fn keypad(lcd: &mut impl Panel, y: i32, legend: impl Fn(u8) -> &'static [u8], star: &[u8], hash_: &[u8]) {
    // landscape: four across, * 0 # down the right, so the pad is three rows
    const COLS: i32 = if const { W > H } { 4 } else { 3 };
    const ORDER: [u8; 12] = if const { W > H } { [1, 2, 3, 10, 4, 5, 6, 0, 7, 8, 9, 11] } else { [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 0, 11] };
    // three keys across the width, 8 px margins, 4 px apart: 72 px keys on the 240 px screen
    const PITCH: i32 = (W - 12) / COLS;
    const KW: i32 = PITCH - 4;
    for (i, &k) in ORDER.iter().enumerate() {
        let (cx, cy) = (8 + (i as i32 % COLS) * PITCH, y + (i as i32 / COLS) * 24);
        ferrite_ui::canvas::banded(lcd, cx, cy, KW, 22, BG, |lcd| {
            lcd.frame_r(cx, cy, KW, 22, 1, LINE);
            let (key, text): (&[u8], &[u8]) = match k {
                10 => (b"*", star),
                11 => (b"#", hash_),
                d => (core::slice::from_ref(&DIGITS[d as usize]), legend(d)),
            };
            let kw = lcd.text4_rows(cx + 6, cy + 16, key, &BODY_B, TEXT, BG, cy + 1, cy + 21);
            let t = w::fit(text, &BODY, KW - 18 - kw);
            lcd.text4_rows(cx + 12 + kw, cy + 16, t, &BODY, SUB, BG, cy + 1, cy + 21);
        });
    }
}

const DIGITS: [u8; 10] = *b"0123456789";
