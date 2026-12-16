//! The help pages' drawing in Ferrite XL (`ui-rt950xl`): the RT-950's key | action rows in its 12 px text, the
//! only pages XL keeps small: a key card's fifteen to seventeen rows don't fit the 16 px lines without leaving rows
//! out (the RM-08's choice) or rewording them. The rows sit under XL's taller bars, closer where a page has more
//! rows than fit 18 px apart. The manual's QR code is the RT-950's.

use crate::screens::help::*;
use ferrite_ui::assets::*;
use ferrite_ui::panel::{Panel, W};
use ferrite_ui::qr::{MANUAL_URL, QR_SIZE};
use ferrite_ui::widgets as w;

/// Where the action column starts; keys are drawn in bold from x = 8, as in the hint bar.
pub(crate) const ACTION_X: i32 = 80;
/// The action column's width (to an 8 px right margin).
pub(crate) const ACTION_W: i32 = W - 8 - ACTION_X;

/// One key | action line at baseline `b`, or a section heading when the key is empty.
fn row(lcd: &mut impl Panel, b: i32, (key, action): Row) {
    if key.is_empty() {
        w::field(lcd, 8, 224, b - 13, b + 4, b, action.as_bytes(), const { &w::st(&UI_12B, BLUE, BG, Align::Left) });
        return;
    }
    key12(lcd, 8, b, key);
    w::field(lcd, ACTION_X, ACTION_W, b - 13, b + 4, b, action.as_bytes(), const { &w::st(&UI_12, SUB, BG, Align::Left) });
}

/// A key in the 12 px bold, its arrows as triangles (as [`w::key_label`] draws it in the body font).
fn key12(lcd: &mut impl Panel, x: i32, b: i32, key: &str) {
    const ADV: i32 = 7;
    let (y0, y1) = (b - 13, b + 4);
    let mut px = x;
    for part in key.as_bytes().split_inclusive(|&c| (0x18..=0x1b).contains(&c)) {
        let (text, arrow) = match part.last() {
            Some(&c) if (0x18..=0x1b).contains(&c) => (&part[..part.len() - 1], Some(c)),
            _ => (part, None),
        };
        px += lcd.text4_rows(px, b, text, &UI_12B, KEYS, BG, y0, y1);
        if let Some(c) = arrow {
            lcd.fill(px, y0, ADV, y1 - y0, BG);
            lcd.tri(px, b - ADV, ADV - 1, [0, 1, 3, 2][(c - 0x18) as usize], KEYS);
            px += ADV;
        }
    }
}

/// A page of rows from the top of the content area, `h` px apart (closer where they'd reach the hint bar), with an
/// optional heading line.
pub(super) fn rows(lcd: &mut impl Panel, head: &[u8], rows: impl Iterator<Item = Row> + Clone, h: i32) {
    let mut b = w::SBAR_H + 16;
    if !head.is_empty() {
        w::field(lcd, 8, W - 16, w::SBAR_H + 1, w::SBAR_H + 19, w::SBAR_H + 15, head, const { &w::st(&UI_12B, TEXT, BG, Align::Left) });
        lcd.fill(0, w::SBAR_H + 20, W, 1, LINE);
        b = w::SBAR_H + 37;
    }
    let n = rows.clone().count() as i32;
    let h = if n > 1 { h.min((w::HINT_Y - 6 - b) / (n - 1)) } else { h };
    for r in rows {
        row(lcd, b, r);
        b += h;
    }
}

/// Where [`manual`] draws the QR code: x, y and the pixels a module (the help tests find it there).
#[cfg(test)]
pub(crate) const QR_AT: (i32, i32, i32) = ((W - (QR_SIZE + 8) * 5) / 2, 30, 5);

/// HELP-2: the QR code, centred, and the address under it.
pub(super) fn manual(lcd: &mut impl Panel) {
    const SCALE: i32 = 5;
    let side = (QR_SIZE + 8) * SCALE;
    let y = 30;
    w::manual_qr(lcd, (W - side) / 2, y, SCALE);
    let t = y + side + 8;
    w::field(lcd, 8, 224, t, t + 17, t + 13, "The full manual".as_bytes(), const { &w::st(&UI_12B, TEXT, BG, Align::Center) });
    w::field(lcd, 8, 224, t + 18, t + 35, t + 31, MANUAL_URL.as_bytes(), const { &w::st(&UI_12, SUB, BG, Align::Center) });
}

/// For the help tests: a key's and an action's widths as the rows draw them (in the 12 px text).
#[cfg(test)]
pub(crate) fn key_w(key: &str) -> i32 {
    key.bytes().map(|c| if (0x18..=0x1b).contains(&c) { 7 } else { text4_width(&[c], &UI_12B) }).sum()
}
#[cfg(test)]
pub(crate) fn text_w(s: &str) -> i32 {
    text4_width(s.as_bytes(), &UI_12)
}
