//! Quick settings (MENU on home; manual chapter 11, MENU-1 and MENU-12 to MENU-22; MenuQuick mock-up): the
//! active slot's nine settings and "0 More". The knob or ◀▶ change the highlighted value live. On a slot in
//! the broadcast band the rows are FM's own (step, AGC, radio monitor, sleep timer: BCR-28).

use super::advanced::Advanced;
use super::fm;
use super::nav::Dest;
use super::shared::*;
use super::{Cx, Hints, View};
use crate::chan::ChannelStore;
use crate::keys::{KeyEvent, Press};
use crate::slot::{band_name, chan_label, mode_chip, Item, QUICK};
use crate::{App, Screen, MENU_TIMEOUT_MS};
use ferrite_core::keys::Key;
use ferrite_ui::fonts::*;
use ferrite_ui::gfx::*;
use ferrite_ui::panel::{Panel, W};
use ferrite_ui::text::Buf;
use ferrite_ui::widgets::{self as w, Row};
use ufmt::uwrite;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Quick {
    /// The highlighted row, 0-9 (9 is "0 More").
    pub row: u8,
}

impl View for Quick {
    fn name(self) -> &'static str {
        "Quick"
    }

    fn mockup(self) -> Option<&'static str> {
        Some("MenuQuick.png")
    }

    fn timeout(self) -> Option<u32> {
        Some(MENU_TIMEOUT_MS) // MENU-28
    }

    fn key(self, app: &mut App, e: KeyEvent, store: &impl ChannelStore) {
        use Press::*;
        let row = self.row;
        if bcast(app) {
            let n = FM_ROWS + 2;
            // BCR-31 (decision 352): the saved stations, the channel browser's Broadcast view
            let stations = |app: &mut App| app.open_screen(Screen::Browse(super::browse::broadcast_view(store, app.set.show_hidden)));
            match (e.key, e.press) {
                (Key::Up, Short | Repeat) => app.screen = Screen::Quick(Quick { row: (row % n + n - 1) % n }),
                (Key::Down, Short | Repeat) => app.screen = Screen::Quick(Quick { row: (row + 1) % n }),
                (Key::Left | Key::Right, Short | Repeat) if row < FM_ROWS => fm::option_change(app, row, if e.key == Key::Right { 1 } else { -1 }),
                (Key::Digit(0), Short) => to_advanced(app),
                (Key::Digit(d @ 1..=FM_ROWS), Short) => app.screen = Screen::Quick(Quick { row: d - 1 }),
                (Key::Digit(STATIONS_KEY), Short) => stations(app),
                (Key::Menu, Short) if row == FM_ROWS => stations(app),
                (Key::Menu, Short) if row > FM_ROWS => to_advanced(app),
                (Key::Menu, Short) => fm::option_change(app, row, 1),
                (Key::Exit, Short) => app.back(),
                _ => {}
            }
            return;
        }
        let item = QUICK[row as usize];
        match (e.key, e.press) {
            (Key::Up, Short | Repeat) => app.screen = Screen::Quick(Quick { row: past_gone((row + 9) % 10, 9) }),
            (Key::Down, Short | Repeat) => app.screen = Screen::Quick(Quick { row: past_gone((row + 1) % 10, 1) }),
            (Key::Digit(0), Short) => to_advanced(app),
            (Key::Digit(9), Short) if crate::NO_BSAVE => {} // the RM-08: no 9 Battery Save
            (Key::Digit(d), Short) => app.screen = Screen::Quick(Quick { row: d - 1 }), // MENU-5
            (Key::Menu, Short) => match item {
                Item::Advanced => to_advanced(app),
                // TSRCH-16: a tone hint: OK uses the heard tone for RX, then asks about TX.
                Item::Tones if heard(app) != 0 => {
                    let (a, t) = (app.active, heard(app));
                    super::probe::set_tone(app, a, t, false);
                    super::confirm::ask(app, super::confirm::Ask::ToneTx(t));
                }
                // MENU 8: save the VFO as a channel, or edit the channel.
                Item::Channel if app.slots[app.active as usize].on_channel() => app.open(Dest::ChannelEdit),
                Item::Channel => app.open(Dest::SaveChannel),
                // VFO-26: on Split, OK types its TX frequency at once, as its toast says
                Item::Offset if app.slot(app.active).cfg().split => super::value::split_entry(app),
                _ => app.open(Dest::value(item)), // MENU-17
            },
            (Key::Hash, Short) => app.reset(item), // MENU-18
            (Key::Star, Short) => app.do_undo(),   // MENU-22
            (Key::Exit, Short) => app.back(),
            _ => {}
        }
    }

    fn knob(self, app: &mut App, d: i32, _: &impl ChannelStore) {
        if bcast(app) {
            if self.row < FM_ROWS {
                fm::option_change(app, self.row, d);
            }
            return;
        }
        app.change(QUICK[self.row as usize % QUICK.len()], d);
    }

    fn render(self, app: &mut App, lcd: &mut impl Panel, cx: &Cx<impl ChannelStore>) {
        let row = self.row;
        if bcast(app) {
            return render_fm(app, lcd, cx, row);
        }
        let a = app.active;
        let sl = app.slots[a as usize];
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
        if let Some(clear) = app.dirty_shape(R_TOP, Mix::new().h(&a).h(&head).h(&m).h(&f).get(), false) {
            if clear {
                body_relayout(app, lcd);
            }
            // MENU-13: whose settings these are.
            w::badge(lcd, 8, HB.0, a, true, BG);
            w::field(lcd, HB.1 - 4, 4, 21 + w::TOP_DY, 39 + w::TOP_DY, 35 + w::TOP_DY, b"", const { &w::st(&BODY, SUB, BG, Align::Left) });
            // a longer head ("VFO · 1.25 m") moves the frequency right: it has room to spare
            let hw = ferrite_ui::gfx::text4_width(head.as_bytes(), &BODY).max(66) + HB.2;
            w::field(lcd, HB.1, hw, 21 + w::TOP_DY, 39 + w::TOP_DY, 35 + w::TOP_DY, head.as_bytes(), const { &w::st(&BODY, SUB, BG, Align::Left) });
            let mut fb = [0u8; 16];
            let n = ferrite_core::freq::format(f, &mut fb);
            w::field(lcd, HB.1 + hw, W - 40 - HB.1 - hw, 21 + w::TOP_DY, 39 + w::TOP_DY, 35 + w::TOP_DY, &fb[..n], const { &w::st(&BODY_B, TEXT, BG, Align::Left) });
            w::field(lcd, W - 40, 32, 21 + w::TOP_DY, 39 + w::TOP_DY, 35 + w::TOP_DY, m.as_bytes(), const { &w::st(&BODY, SUB, BG, Align::Right) });
            lcd.fill(0, 40, W, 1, LINE);
        }
        let mut gone = Buf::<24>::new();
        if w::SHORT {
            // the RM-08's menus: five rows under the header, scrolling (no Battery Save row: 0 More in its place)
            use super::land::{nm, val};
            let skip = |j: usize| if crate::NO_BSAVE && j >= GONE as usize { j + 1 } else { j };
            let n = QUICK.len() - crate::NO_BSAVE as usize;
            let sel = if crate::NO_BSAVE && row > GONE { row as usize - 1 } else { row as usize };
            gone = app.menu_list(lcd, 41, super::land::M_ROWS - 1, n, sel, |app, j| {
                let i = skip(j);
                let item = QUICK[i];
                (Some(((i + 1) % 10) as u8), nm(item.name().as_bytes()), val(row_value(app, item).as_bytes()), !app.is_default(item), app.greyed(item).is_some())
            });
        }
        for (i, item) in QUICK.into_iter().enumerate() {
            if crate::NO_BSAVE && i == GONE as usize {
                continue; // the RM-08: no Battery Save row; 0 More moves up into its place
            }
            let v = row_value(app, item);
            let r = Row {
                num: Some(((i + 1) % 10) as u8),
                name: item.name().as_bytes(),
                value: v.as_bytes(),
                dot: !app.is_default(item),
                selected: i as u8 == row,
                grey: app.greyed(item).is_some(),
            };
            if w::SHORT {
                // (drawn by menu_list above)
            } else {
                app.menu_row(lcd, i, 41 + 22 * i as i32, 22, &r); // ten rows: 22 px, the menus' text (decision 372)
            }
        }
        let item = QUICK[row as usize];
        let why = app.greyed(item);
        let mut p = Buf::<16>::new();
        let _ = uwrite!(p, "MENU {}", (row + 1) % 10);
        use super::groups::Help;
        let help = match why {
            _ if item == Item::Tones && heard(app) != 0 => Help::Why("OK uses the heard tone."),
            Some(w) => Help::Why(w),
            None => Help::Note(Some(item.help(!sl.on_channel()))),
        };
        if w::SHORT {
            app.menu_help(lcd, 41, help, p.as_bytes(), gone.as_bytes());
        } else {
            app.help_note(lcd, HELP.0, HELP.1, help, p.as_bytes());
        }
    }

    fn hints(self, app: &App) -> Hints {
        if bcast(app) {
            return if self.row == 0 || self.row >= FM_ROWS {
                Hints::new(&[(ARROWS_UD, "Move"), ("OK", "Open"), ("BACK", "Back")])
            } else {
                Hints::new(&[(ARROWS_UD, "Move"), ("Knob", "Change"), ("BACK", "Back")])
            };
        }
        if app.undo.is_some() {
            Hints::new(&[("Knob", "Change"), ("*", "Undo"), ("BACK", "Back")])
        } else if self.row == 9 {
            Hints::new(&[(ARROWS_UD, "Move"), ("OK", "Open"), ("BACK", "Back")])
        } else if QUICK[self.row as usize] == Item::Tones && heard(app) != 0 {
            Hints::new(&[(ARROWS_UD, "Move"), ("OK", "Use heard"), ("BACK", "Back")])
        } else {
            Hints::new(&[(ARROWS_UD, "Move"), ("Knob", "Change"), ("BACK", "Back")])
        }
    }
}

/// A row's value as drawn (the UI readback reads it too, LINK-19).
pub(crate) fn row_value(app: &App, item: Item) -> Buf<32> {
    let mut v = Buf::<32>::new();
    let mut t = Buf::<16>::new();
    app.item_text(item, true, &mut t);
    v.set(t.as_bytes());
    if item == Item::Tones && heard(app) != 0 {
        // TSRCH-16: "heard 88.5" (decision 372: the set tone beside it no longer fit at 14 px; the help line says
        // OK uses it)
        let mut h = Buf::<24>::new();
        super::shared::heard_text(heard(app), app.slot(app.active).cfg().rx_tone, &mut h);
        v.set(b"heard");
        v.push(&h.as_bytes()[5..]);
    }
    v
}

/// The header's slot letter: its top, where the text after it starts, the gap before the frequency. On the RM-08
/// the 17 px letter fills the row from the status bar to the rule at 40 with its letter on the text's baseline, and
/// the text starts clear of it (it used to start inside it, cutting its right edge; the user, Dec 10, 2026).
const HB: (i32, i32, i32) = if LARGE { (w::SBAR_H, 30, 8) } else { (23, 26, 0) };

/// The active slot is in the broadcast band: quick settings are FM's (the readback says so).
pub(crate) fn fm_rows(app: &App) -> bool {
    bcast(app)
}

/// FM's rows on a broadcast slot (BCR-28), then "5 Saved stations" (BCR-31) and "0 More".
const FM_ROWS: u8 = fm::OPTIONS.len() as u8;
const STATIONS_KEY: u8 = FM_ROWS + 1;

/// The active slot is in the broadcast band: quick settings are FM's.
fn bcast(app: &App) -> bool {
    app.in_bcast_band(app.active)
}

/// BCR-28: FM's rows for a slot in the broadcast band, in quick settings' own style.
fn render_fm(app: &mut App, lcd: &mut impl Panel, cx: &Cx<impl ChannelStore>, row: u8) {
    let a = app.active;
    let f = (app.tuned_freq(a) / 1000) as u16;
    let mut fb = Buf::<16>::new();
    fm::fm_mhz(f, &mut fb);
    fb.push(b" MHz");
    if let Some(clear) = app.dirty_shape(R_TOP, Mix::new().h(&a).h(&fb).get(), true) {
        if clear {
            body_relayout(app, lcd);
        }
        w::badge(lcd, 8, HB.0, a, true, BG);
        w::field(lcd, HB.1 - 4, 4, 21 + w::TOP_DY, 39 + w::TOP_DY, 35 + w::TOP_DY, b"", const { &w::st(&BODY, SUB, BG, Align::Left) });
        // (the RM-08's 16 px: "100.6 MHz" is 90 px)
        const FW: i32 = if LARGE { 96 } else { 66 };
        w::field(lcd, HB.1, FW, 21 + w::TOP_DY, 39 + w::TOP_DY, 35 + w::TOP_DY, fb.as_bytes(), const { &w::st(&BODY_B, TEXT, BG, Align::Left) });
        w::field(lcd, HB.1 + FW, W - 8 - HB.1 - FW, 21 + w::TOP_DY, 39 + w::TOP_DY, 35 + w::TOP_DY, "Broadcast FM".as_bytes(), const { &w::st(&BODY, SUB, BG, Align::Right) });
        lcd.fill(0, 40, W, 1, LINE);
    }
    let mut gone = Buf::<24>::new();
    if w::SHORT {
        // the RM-08's menus: five rows under the header, scrolling
        gone = app.menu_list(lcd, 41, super::land::M_ROWS - 1, FM_ROWS as usize + 2, row as usize, |app, i| {
            let i = i as u8;
            let mut v = Buf::<24>::new();
            let (name, dot) = if i < FM_ROWS {
                (fm::OPTIONS[i as usize].0, fm::option_text(app, cx.dev, i, &mut v))
            } else {
                v.set(b">");
                (if i == FM_ROWS { "Saved stations" } else { "More" }, false)
            };
            (Some(if i <= FM_ROWS { i + 1 } else { 0 }), super::land::nm(name.as_bytes()), v, dot, false)
        });
    }
    for i in 0..=FM_ROWS + 1 {
        let mut v = Buf::<24>::new();
        let (name, dot) = if i < FM_ROWS {
            (fm::OPTIONS[i as usize].0, fm::option_text(app, cx.dev, i, &mut v))
        } else {
            v.set(b">");
            (if i == FM_ROWS { "Saved stations" } else { "More" }, false)
        };
        let num = if i <= FM_ROWS { i + 1 } else { 0 };
        let r = Row { num: Some(num), name: name.as_bytes(), value: v.as_bytes(), dot, selected: i == row, grey: false };
        if w::SHORT {
            // (drawn by menu_list above)
        } else {
            app.menu_row(lcd, i as usize, 41 + 25 * i as i32, 25, &r);
        }
    }
    let i = row.min(FM_ROWS + 1);
    let help = match i {
        _ if i < FM_ROWS => fm::OPTIONS[i as usize].1,
        _ if i == FM_ROWS => txt!("Your broadcast channels: OK plays one.", rm08 = "Your broadcast channels: Push plays one."),
        _ => txt!("Every setting, by group."),
    };
    let mut p = Buf::<16>::new();
    let _ = uwrite!(p, "MENU {}", if i <= FM_ROWS { i + 1 } else { 0 });
    if w::SHORT {
        app.menu_help(lcd, 41, super::groups::Help::Note(Some(help)), p.as_bytes(), gone.as_bytes());
    } else {
        app.help_txt(lcd, HELP.0, HELP.1, help, p.as_bytes());
    }
}

/// DISP-31: the slot moved into or out of the broadcast band with the screen open, so the rows' pitch changed (22 px
/// for the ten settings, 25 px for FM's six): blank the rows' area and redraw every row, or the old layout's rows
/// stay where the new one draws none (the monkey's seed 1001: Quick, then an FM station retunes the slot).
fn body_relayout(app: &mut App, lcd: &mut impl Panel) {
    lcd.fill(0, 41, if w::SHORT { super::land::M_LIST_W } else { W }, HELP.0 - 41, BG);
    app.forget(R_ROW, QUICK.len());
}

/// The help box under the rows: (y, height); the short screen's rows end there too.
const HELP: (i32, i32) = if w::SHORT { (w::HINT_Y, 0) } else { (265, 33) };

/// The row the RM-08 has no setting for: 9 Battery Save (it has no receiver sleep, `crate::NO_BSAVE`).
const GONE: u8 = 8;

/// ▲▼ landing on the missing row (the RM-08's 9) step on past it, `d` the step (1 down, 9 up).
#[inline(always)] // a constant on the RT-950: nothing of it there
fn past_gone(r: u8, d: u8) -> u8 {
    if crate::NO_BSAVE && r == GONE {
        (r + d) % 10
    } else {
        r
    }
}

/// The active slot's tone hint (TSRCH-16), 0 none.
fn heard(app: &App) -> u16 {
    app.heard[app.active as usize]
}

/// MENU 0 from quick settings: advanced settings, one level down (BACK returns here, MENU-24).
fn to_advanced(app: &mut App) {
    app.push_back();
    app.screen = Screen::Advanced(Advanced { row: 0, from_quick: true });
}
