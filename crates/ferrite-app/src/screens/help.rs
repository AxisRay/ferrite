//! Help, inside About (MENU 0 9 8; manual chapter 36, HELP-1 to HELP-6): the manual's QR code, the key card and the LEDs as
//! pages, reached with ◀▶ like the self-test. Read only, rarely opened: the text lives in slow flash.

use super::shared::*;
use crate::App;
use ferrite_ui::fonts::*;
use ferrite_ui::gfx::*;
use ferrite_ui::panel::{Panel, H, W};
use ferrite_ui::qr::{MANUAL_URL, QR_SIZE};
use ferrite_ui::widgets as w;

/// A key and what it does; a row with an empty key is a section heading.
pub(crate) type Row = (&'static str, &'static str);

/// A table's rows: "key|action" items, each ended by a NUL (one string, not a table of slice pairs).
pub(crate) fn rows_of(t: &'static str) -> impl Iterator<Item = Row> + Clone {
    ferrite_core::strtab::items(t).map(|r| r.split_once('|').unwrap_or(("", r)))
}

/// Where the action column starts; keys are drawn in bold from x = 8, as in the hint bar.
pub(crate) const ACTION_X: i32 = if W > ferrite_ui::panel::H { 120 } else { 80 }; // the RM-08's key names are longer ("Hold mic EXIT")
/// The action column's width (to an 8 px right margin).
pub(crate) const ACTION_W: i32 = W - 8 - ACTION_X;
const ROW_H: i32 = 18;

/// HELP-3: home's keys (Appendix B, the key card), one line each.
pub(crate) const HOME_KEYS: &str = concat!(
    "Knob \x18\x19|Tune or step channels\0",
    "\x1b\x1a|Band, or zone\0",
    "0-9|Type freq or channel\0",
    "*|Mute slot; point\0",
    "ABC|Next slot, A-B-C\0", // the SLOT key, named as it is marked
    "Hold ABC|Edit the slot\0",
    "V/M|VFO or channel\0",
    "Hold V/M|Zones\0",
    "MENU|Quick settings\0",
    "Hold MENU|More settings\0",
    "MENU 0|Menu by number\0",
    "#|Help; pause watch\0", // HOME-10 (decision 376): Status is MENU 0 0
    "Hold #|Key lock\0",
    "Hold *|Quick menu\0",
    "Hold BACK|Home, from anywhere\0",
);

/// HELP-3: the side keys and PTTs.
pub(crate) const SIDE_KEYS: &str = concat!(
    "|SIDE1 (PF1)\0",
    "Tap|Monitor on or off\0",
    "Hold|Monitor while held\0",
    "+ Knob \x18\x19|Squelch\0",
    "+ \x1b\x1a|Clarifier\0",
    "|SIDE2 (PF2)\0",
    "Tap|Scan start or stop\0",
    "Hold|Frequency counter\0",
    "+ Knob \x18\x19|1 MHz or 10 channels\0",
    "|PTT\0",
    "PTT A|Transmit, active slot\0",
    "PTT B|Transmit on slot B\0",
    "PTT+SIDE2|Tone burst\0",
);

/// HELP-5: the menu numbers most often wanted (MENU, then the digits).
pub(crate) const MENU_NOS: &str = concat!(
    "0 0|Status page\0",
    "0 2 1|Channels\0",
    "0 2 3|Zones\0",
    "0 2 6|FM broadcast\0",
    "0 3 1 6|Band scope\0",
    "0 3 2|Frequency counter\0",
    "0 3 3|HF mode\0",
    "0 3 5|Tone search\0",
    "0 4 1|Event log\0",
    "0 5 1|APRS heard\0",
    "0 5 2|Messages\0",
    "0 7 2|Home layout\0",
    "0 9 2 1|Bluetooth\0",
    "0 9 7 1|Run setup again\0",
);

/// HELP-6: what the LEDs say (DISP-17, DISP-21, DISP-30, SAFE-8.1), the colour or pattern in the key column.
pub(crate) const LEDS: &str = concat!(
    "|Steady\0",
    "Red|Transmitting\0",
    "Green|Receiving\0",
    "Red, idle|Fault: off, then on\0",
    "|Flashing\0",
    "Green|Fast: back to stock\0",
    "R, G, R|Unread, every 2 s\0",
    "|Screen dark: battery, every 5 s\0",
    "Green|Over 80 %\0",
    "Yellow|31 to 80 %\0",
    "Red|30 % or less\0",
    "|MENU 0 7 6 sets them\0",
);

/// One key | action line at baseline `b`, or a section heading when the key is empty.
fn row(lcd: &mut impl Panel, b: i32, (key, action): Row) {
    if key.is_empty() {
        w::field(lcd, 8, W - 16, b - 13, b + 4, b, action.as_bytes(), const { &w::st(&BODY_B, BLUE, BG, Align::Left) });
        return;
    }
    w::key_label(lcd, 8, b, key, "", BG, true);
    w::field(lcd, ACTION_X, ACTION_W, b - 13, b + 4, b, action.as_bytes(), const { &w::st(&BODY, SUB, BG, Align::Left) });
}

/// Landscape: the rows in two columns, each a key and its action (fitted to the column: the RT-950's key card is
/// wider than half the screen).
pub(crate) const COL_W: i32 = (W - 4) / 2;

#[inline(always)]
fn rows_land(lcd: &mut impl Panel, head: &[u8], rows: impl Iterator<Item = Row> + Clone, h: i32) {
    if LARGE {
        return rows_large(lcd, head, rows);
    }
    let mut top = 37;
    if !head.is_empty() {
        w::field(lcd, 8, W - 16, 22, 40, 36, head, const { &w::st(&BODY_B, TEXT, BG, Align::Left) });
        lcd.fill(0, 41, W, 1, LINE);
        top = 58;
    }
    let n = rows.clone().count() as i32;
    let per = (n + 1) / 2;
    let kcs = land_keys(lcd, rows.clone());
    for (i, (key, action)) in rows.enumerate() {
        let (c, r) = (i as i32 / per, i as i32 % per);
        let (x, b) = (4 + c * COL_W, top + r * h);
        let kc = (kcs[c.min(1) as usize]).max(w::key_label(lcd, 0, 0, key, "", BG, false)) + 12;
        if b + 4 > w::HINT_Y {
            break;
        }
        if key.is_empty() {
            w::field(lcd, x + 4, COL_W - 8, b - 13, b + 4, b, w::fit(action.as_bytes(), &BODY_B, COL_W - 8), const { &w::st(&BODY_B, BLUE, BG, Align::Left) });
            continue;
        }
        w::key_label(lcd, x + 4, b, key, "", BG, true);
        w::field(lcd, x + 4 + kc, COL_W - kc - 8, b - 13, b + 4, b, w::fit(action.as_bytes(), &BODY, COL_W - kc - 8), &w::st(&BODY, SUB, BG, Align::Left));
    }
    lcd.fill(4 + COL_W - 2, 24, 1, w::HINT_Y - 28, LINE);
}

/// The RM-08's help page (16 px): one column, a key and its action on each line, 19 px apart; the rows past the
/// hint bar are left out (the manual has every key), an action too long for its line fitted.
#[inline(always)]
fn rows_large(lcd: &mut impl Panel, head: &[u8], rows: impl Iterator<Item = Row> + Clone) {
    let mut b = 38;
    if !head.is_empty() {
        // (under the RM-08's 23 px bar's rule)
        w::field(lcd, 8, W - 16, 24, 43, 39, head, const { &w::st(&BODY_B, TEXT, BG, Align::Left) });
        lcd.fill(0, 43, W, 1, LINE);
        b = 62;
    }
    for (key, action) in rows {
        if b + 4 > w::HINT_Y {
            break;
        }
        if key.is_empty() {
            w::field(lcd, 8, W - 16, b - 15, b + 4, b, w::fit(action.as_bytes(), &BODY_B, W - 16), const { &w::st(&BODY_B, BLUE, BG, Align::Left) });
        } else {
            w::key_label(lcd, 8, b, key, "", BG, true);
            w::field(lcd, ACTION_X, ACTION_W, b - 15, b + 4, b, w::fit(action.as_bytes(), &BODY, ACTION_W), const { &w::st(&BODY, SUB, BG, Align::Left) });
        }
        b += BODY_STEP;
    }
}

/// A page of rows from the top of the content area, `h` px apart, with an optional heading line.
fn rows(lcd: &mut impl Panel, head: &[u8], rows: impl Iterator<Item = Row> + Clone, h: i32) {
    if const { W > H } {
        return rows_land(lcd, head, rows, h);
    }
    let mut b = 37;
    if !head.is_empty() {
        w::field(lcd, 8, W - 16, 22, 40, 36, head, const { &w::st(&BODY_B, TEXT, BG, Align::Left) });
        lcd.fill(0, 41, W, 1, LINE);
        b = 58;
    }
    for r in rows {
        if w::SHORT && b + 4 > w::HINT_Y {
            break; // a short screen: the rows that would run into the hint bar are left out
        }
        row(lcd, b, r);
        b += h;
    }
}

/// HELP-4: the holds page's rows: closer than the others' so its 17 lines fit above the hint bar.
const HOLD_ROW_H: i32 = 16;

/// HELP-4: the ten hold digits, from the table the shortcut list (MENU 0 9 1 3) runs.
const DIGITS: &str = "0123456789";

/// HELP-4: how many rows [`HOLD_KEYS`] has.
pub(crate) const HOLD_N: usize = 6;

/// HELP-4: the holds that aren't digit shortcuts, before the ten (EDIT-1, KEY-26, MENU-2, KEY-5, HOME-17,
/// KEY-13; decision 376: the key holds first, as # opens this page first).
pub(crate) const HOLD_KEYS: &str = concat!(
    "ABC|Edit the slot\0",
    "V/M|Zones\0",
    "MENU|More settings\0",
    "BACK|Home, from anywhere\0",
    "*|Quick menu\0",
    "#|Key lock\0",
);

/// Where the QR code is drawn: x, y and the pixels a module. Centred with the address under it; on a landscape
/// screen at the left with the address beside it, 5 px a module.
pub(crate) const QR_AT: (i32, i32, i32) = if const { W > H } {
    // (4 px a module: the 16 px heading and address beside it)
    (4, 30, 4)
} else {
    // 5 px a module, smaller when the code, its gap and the two lines under it wouldn't fit above the hint bar
    const SCALE: i32 = { let s = (w::HINT_Y - 30 - 8 - 36) / (QR_SIZE + 8); if s < 5 { s } else { 5 } };
    ((W - (QR_SIZE + 8) * SCALE) / 2, 30, SCALE)
};

/// HELP-2: the QR code, centred, and the address under it.
fn manual(lcd: &mut impl Panel) {
    const SCALE: i32 = QR_AT.2;
    let side = (QR_SIZE + 8) * SCALE;
    let y = QR_AT.1;
    w::manual_qr(lcd, QR_AT.0, y, SCALE);
    if const { W > H } {
        // beside the code: the heading, then the address on three lines at its slashes
        let x = QR_AT.0 + side + 8;
        w::field(lcd, x, W - 8 - x, 60, 77, 73, b"The full manual", const { &w::st(&BODY_B, TEXT, BG, Align::Left) });
        let u = MANUAL_URL.as_bytes();
        let a = u.iter().position(|&c| c == b'/').map_or(0, |i| i + 2).min(u.len());
        let b = u[a..].iter().position(|&c| c == b'/').map_or(u.len(), |i| a + i);
        for (i, part) in [&u[..a], &u[a..b], &u[b..]].into_iter().enumerate() {
            let t = 100 + 16 * i as i32 + 3 * LARGE as i32 * i as i32;
            w::field(lcd, x, W - 8 - x, t - 13, t + 3, t, part, const { &w::st(&BODY, SUB, BG, Align::Left) });
        }
        return;
    }
    let t = y + side + 8;
    w::field(lcd, 8, W - 16, t, t + 17, t + 13, "The full manual".as_bytes(), const { &w::st(&BODY_B, TEXT, BG, Align::Center) });
    w::field(lcd, 8, W - 16, t + 18, t + 35, t + 31, MANUAL_URL.as_bytes(), const { &w::st(&BODY, SUB, BG, Align::Center) });
}

/// Which help page, drawn once per visit (the page is static).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Help {
    Manual,
    HomeKeys,
    SideKeys,
    Digits,
    MenuNos,
    Leds,
}

crate::screens::shared::mix_enum!(Help);

pub(crate) fn render(app: &mut App, lcd: &mut impl Panel, h: Help) {
    if !app.dirty(R_TOP, Mix::new().h(&h).get()) {
        return;
    }
    lcd.fill(0, w::SBAR_H + 1, W, w::HINT_Y - w::SBAR_H - 1, BG); // (21 on the RT-950)
    match h {
        Help::Manual => manual(lcd),
        Help::HomeKeys => rows(lcd, b"", rows_of(CARD_HOME), ROW_H),
        Help::SideKeys => rows(lcd, b"", rows_of(CARD_SIDE), ROW_H),
        Help::Digits => {
            // a plain array: core's iterator adapters (a zip) would land in fast flash; the heading a row of its own
            const N: usize = 1 + HOLD_N + 10;
            let mut all: [Row; N] = [("", ""); N];
            all[0] = ("", "Shortcuts - long press (hold)");
            for (i, k) in rows_of(CARD_HOLDS).enumerate() {
                if let Some(r) = all.get_mut(1 + i) {
                    *r = k;
                }
            }
            for (d, r) in all[1 + HOLD_N..].iter_mut().enumerate() {
                *r = (DIGITS.get(d..d + 1).unwrap_or(""), super::shortcut::SHORTCUTS[d]);
            }
            rows(lcd, b"", all.iter().copied(), HOLD_ROW_H)
        }
        Help::MenuNos => rows(lcd, "MENU, then the number".as_bytes(), rows_of(MENU_NOS), ROW_H),
        Help::Leds => rows(lcd, b"", rows_of(LEDS), ROW_H),
    }
}

/// The RM-08's key card (HELP-3, HELP-4; its keys: UI-RULES.md rule 1), drawn in two columns: home's taps, then
/// its holds (BAND for ◀▶; the mic's A/B, V/M and EXIT, the knob's push). Menu numbers have their own page.
const RM08_HOME_KEYS: &str = concat!(
    "Knob \x18\x19|Tune or step\0",
    "BAND|Band, or zone\0",
    "0-9|Freq or channel\0",
    "*|Mute; point\0",
    "A/B|Next slot\0",
    "V/M|VFO or channel\0",
    "MENU|Quick settings\0",
    "#|This help\0",
    "|Hold\0",
    "A/B|Edit the slot\0",
    "V/M|Zones\0",
    "Push|More settings\0",
    "#|Key lock\0",
    "*|Quick menu\0",
    "mic EXIT|Home\0",
);

/// The RM-08's keys in place of the side keys: the mic's P1 (the front panel's "-" taps as it does), P2 and PTT.
const RM08_SIDE_KEYS: &str = concat!(
    "|P1 on the mic\0",
    "Tap|Monitor on/off\0",
    "Hold|Open while held\0",
    "+ Knob|Squelch\0",
    "|- on the front\0",
    "Tap|Monitor on/off\0",
    "Hold|GPS position\0",
    "|P2 on the mic\0",
    "Tap|Scan on or off\0",
    "Hold|Freq counter\0",
    "+ Knob|1 MHz, 10 ch\0",
    "|PTT\0",
    "+ P2|Tone burst\0",
);

/// The RM-08's key holds: the mic's A/B, V/M and EXIT, the knob's push (the front panel's MENU and EXIT keep the
/// holds printed on them).
const RM08_HOLD_KEYS: &str = concat!(
    "A/B|Edit the slot\0",
    "V/M|Zones\0",
    "Push|More settings\0",
    "mic EXIT|Home\0",
    "*|Quick menu\0",
    "#|Key lock\0",
);

/// This radio's key card.
pub(crate) const CARD_HOME: &str = by_radio!(HOME_KEYS, rm08 = RM08_HOME_KEYS);
pub(crate) const CARD_SIDE: &str = by_radio!(SIDE_KEYS, rm08 = RM08_SIDE_KEYS);
pub(crate) const CARD_HOLDS: &str = by_radio!(HOLD_KEYS, rm08 = RM08_HOLD_KEYS);

/// Landscape: the widest key that sets where its column's actions start.
const KEY_CAP: i32 = 40; // five characters: "Knob ▲▼" and "+ Knob" push their own

/// Landscape: where each column's actions start, after its widest key: the actions keep what room the column has,
/// and a key wider than [`KEY_CAP`] pushes only its own action along.
#[inline(always)]
pub(crate) fn land_keys(lcd: &mut impl Panel, rows: impl Iterator<Item = Row> + Clone) -> [i32; 2] {
    let per = (rows.clone().count() as i32 + 1) / 2;
    let mut kcs = [0; 2];
    for (i, r) in rows.enumerate() {
        let kw = if r.0.is_empty() { 0 } else { w::key_label(lcd, 0, 0, r.0, "", BG, false) };
        let c = (i as i32 / per).min(1) as usize;
        if kw <= KEY_CAP {
            kcs[c] = kcs[c].max(kw);
        }
    }
    kcs
}
