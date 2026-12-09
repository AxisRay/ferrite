//! Edit in place (hold SLOT; manual chapters 6 and 9, EDIT-1 to EDIT-7; HomeEdit mock-up): the active slot's
//! settings as a 3 x 3 grid, arrows pick, the knob changes at once. On a channel, hold SLOT opens the channel
//! version instead ([`super::chedit`]: zone, name, frequency and 12 settings).

use super::nav::Dest;
use super::shared::*;
use super::{Cx, Hints, View};
use crate::chan::ChannelStore;
use crate::keys::{KeyEvent, Press};
use crate::slot::GRID;
use crate::{App, Screen, EDIT_IDLE_MS};
use ferrite_core::keys::Key;
use ferrite_ui::assets::*;
use ferrite_ui::fonts::*;
use ferrite_ui::gfx::*;
use ferrite_ui::panel::{Panel, H, W};
use ferrite_ui::text::Buf;
use ferrite_ui::widgets as w;
use ufmt::uwrite;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Edit {
    /// The focused cell, 0-8, row by row.
    pub cell: u8,
}

impl View for Edit {
    /// KEY-19: ◀▶ move across the edit grid; the knob changes the cell.
    fn own_arrows(self) -> bool {
        true
    }

    fn name(self) -> &'static str {
        "Edit"
    }

    fn mockup(self) -> Option<&'static str> {
        Some("HomeEdit.png")
    }

    fn title(self, app: &App, b: &mut Buf<10>) {
        let _ = uwrite!(b, "EDIT {}", w::LETTERS[app.active as usize] as char);
    }

    fn timeout(self) -> Option<u32> {
        Some(EDIT_IDLE_MS) // EDIT-6
    }

    fn key(self, app: &mut App, e: KeyEvent, _: &impl ChannelStore) {
        use Press::*;
        let cell = self.cell;
        let (r, c) = (cell / 3, cell % 3);
        let mv = |r: u8, c: u8| Screen::Edit(Edit { cell: r * 3 + c });
        if const { W > H } {
            // the RM-08's list: up and down pick a row, the knob changes it; BAND (its one sideways key, the
            // RT-950's right) steps it as the knob does, for the mic's keys
            match (e.key, e.press) {
                (Key::Up, Short | Repeat) => return app.screen = Screen::Edit(Edit { cell: cell.saturating_sub(1) }),
                (Key::Down, Short | Repeat) => return app.screen = Screen::Edit(Edit { cell: (cell + 1).min(GRID.len() as u8 - 1) }),
                (Key::Left | Key::Right, Short | Repeat) => return app.change(GRID[cell as usize], if e.key == Key::Right { 1 } else { -1 }),
                _ => {}
            }
        }
        match (e.key, e.press) {
            // EDIT-3: arrows pick, the knob changes.
            (Key::Up, Short | Repeat) => app.screen = mv(r.saturating_sub(1), c),
            (Key::Down, Short | Repeat) => app.screen = mv((r + 1).min(2), c),
            (Key::Left, Short | Repeat) => app.screen = mv(r, c.saturating_sub(1)),
            (Key::Right, Short | Repeat) => app.screen = mv(r, (c + 1).min(2)),
            (Key::Exit | Key::Slot, Short) => app.back(), // EDIT-6: leaves the edit, one level back
            (Key::Star, Short) => app.do_undo(),
            (Key::Hash, Short) => app.reset(GRID[cell as usize]),
            // OK on a cell: its bigger editor (MENU-17).
            (Key::Menu, Short) => app.open(Dest::value(GRID[cell as usize])),
            _ => {}
        }
    }

    fn knob(self, app: &mut App, d: i32, _: &impl ChannelStore) {
        app.change(GRID[self.cell as usize], d);
    }

    fn render(self, app: &mut App, lcd: &mut impl Panel, cx: &Cx<impl ChannelStore>) {
        if const { W > H } {
            return land(app, lcd, cx, self.cell);
        }
        let (live, cell) = (cx.live, self.cell);
        let a = app.active;
        let mut head = Buf::<32>::new();
        app.head_text(a, live, cx.store, &mut head);
        if app.dirty(R_TOP, Mix::new().h(&a).h(&head).get()) {
            w::badge(lcd, 7, 26, a, true, BG);
            w::field(lcd, 21, 6, 25, 42, 38, b"", const { &w::st(&BODY, SUB, BG, Align::Left) });
            w::field(lcd, 27, W - 80, 25, 42, 38, w::fit(head.as_bytes(), &BODY, W - 80), const { &w::st(&BODY, SUB, BG, Align::Left) }); // HOME-4.3
            w::tag(lcd, W - 8, 25, b"EDIT", BLUE, BG); // EDIT-1
        }
        let f = app.label(a, app.shown_freq(a, live)); // VFO-18.2: the 8.33 kHz channel name
        // R_FREQ is grid cell 6's region (R_ROW + 6): the frequency uses R_SUB.
        if app.dirty(R_SUB, Mix::new().h(&f).get()) {
            w::freq(lcd, 7, W - 8, 76, f, &DIG_46, &DIG_28, TEXT, SUB, BG);
        }
        let cfg = *app.slots[a as usize].cfg();
        // three cells across the width from x 7, 5 px apart: 72 px cells on the 240 px screen
        // landscape: the RT-950's 72 px cells at the left, the other slots beside them
        // (the RM-08's 16 px text: three cells across the whole width, 41 px apart; the other slots are on home)
        const CELL_PITCH: i32 = (W - 9) / 3;
        const G: (i32, i32, i32) = if LARGE { (82, 41, 40) } else { (85, 36, 31) };
        for (i, item) in GRID.into_iter().enumerate() {
            let mut v = Buf::<16>::new();
            item.text(&cfg, false, &mut v);
            if item == crate::slot::Item::Offset && cfg.split {
                // "TX 145.920" is 70 px in the 62 px cell: "Split" here; hold 7 shows its TX (VFO-26.6)
                v.set(b"Split");
            }
            let focused = i as u8 == cell;
            let grey = app.greyed(item).is_some();
            let (x, y) = (7 + (i as i32 % 3) * CELL_PITCH, G.0 + (i as i32 / 3) * G.1);
            app.grid_cell(lcd, i, x, y, CELL_PITCH - 5, G.2, item.label().as_bytes(), v.as_bytes(), focused, grey);
        }
        // The note under the grid: why the focused setting is greyed (EDIT-7), or what hold 9 does.
        let why = app.greyed(GRID[cell as usize]);
        let vfo = !app.slots[a as usize].on_channel();
        if app.dirty(R_NOTE, Mix::new().h(&why).h(&vfo).get()) {
            match why {
                Some(t) => {
                    let mut b = Buf::<40>::new();
                    b.push(GRID[cell as usize].label().as_bytes());
                    b.push(b": ");
                    b.push(t.as_bytes());
                    w::field(lcd, 7, W - 14, NOTE.0, NOTE.1, NOTE.2, b.as_bytes(), const { &w::st(&BODY, AMBER, BG, Align::Left) });
                }
                None if vfo => w::key_line(lcd, 7, W - 7, NOTE.2, "Hold 9", "save as a channel", BG),
                None => w::key_line(lcd, 7, W - 7, NOTE.2, "Hold 0", "jumps to the home channel", BG),
            }
        }
        if const { W > H } {
            return;
        }
        other_slots(app, lcd, live);
    }

    fn hints(self, app: &App) -> Hints {
        if const { W > H } {
            // (the knob changes it; BAND, the RM-08's one sideways key, steps it on as well)
            return if app.undo.is_some() {
                Hints::new(&[("Knob", "Change"), ("*", "Undo"), ("BACK", "Done")])
            } else {
                Hints::new(&[(ARROWS_UD, "Pick"), ("Knob", "Change"), ("BACK", "Done")])
            };
        }
        // Four pairs don't fit at 12 px where the mock-ups' smaller text has them; the knob always stays named
        // (MENU-16) and "* Undo" takes a place while it is offered (EDIT-4, MENU-22).
        if app.undo.is_some() {
            Hints::new(&[("Knob", "Change"), ("*", "Undo"), ("BACK", "Done")])
        } else {
            Hints::new(&[(ARROWS_4, "Pick"), ("Knob", "Change"), ("BACK", "Done")])
        }
    }
}

/// The RM-08's edit (bench feedback Dec 8, 2026: the 3 x 3 grid was "way too tiny"): the slot and its frequency
/// on one line, then the settings as the menus' rows (18 px, four in sight, scrolling), the note on the menus'
/// help line at the foot.
#[inline(always)]
fn land(app: &mut App, lcd: &mut impl Panel, cx: &Cx<impl ChannelStore>, cell: u8) {
    use super::land::{nm, val, M_ROW_H};
    let live = cx.live;
    let a = app.active;
    let mut head = Buf::<32>::new();
    app.head_text(a, live, cx.store, &mut head);
    const TOP: i32 = w::SBAR_H;
    const HEAD_H: i32 = 32;
    let f = app.label(a, app.shown_freq(a, live));
    if app.dirty(R_TOP, Mix::new().h(&a).h(&head).h(&f).get()) {
        ferrite_ui::canvas::banded(lcd, 0, TOP, W, HEAD_H, BG, |b| {
            b.fill(0, TOP, W, HEAD_H, BG);
            w::badge(b, 8, TOP + 8, a, true, BG);
            let fw = 150;
            b.text4_rows(30, TOP + 23, w::fit(head.as_bytes(), &UI_16B, W - 30 - fw - 8), &UI_16B, SUB, BG, TOP + 2, TOP + HEAD_H - 2);
            w::freq(b, W - 8 - fw, W - 8, TOP + 27, f, &DIG_28, &DIG_17, TEXT, SUB, BG);
            b.fill(0, TOP + HEAD_H - 1, W, 1, LINE);
        });
    }
    let cfg = *app.slots[a as usize].cfg();
    const SHOWN: usize = 4;
    let y = TOP + HEAD_H;
    let gone = app.menu_list(lcd, y, SHOWN, GRID.len(), cell as usize, |app, i| {
        let item = GRID[i];
        let mut v = Buf::<16>::new();
        item.text(&cfg, false, &mut v);
        if item == crate::slot::Item::Offset && cfg.split {
            v.set(b"Split");
        }
        (None, nm(item.label().as_bytes()), val(v.as_bytes()), false, app.greyed(item).is_some())
    });
    // the rows end 2 px over the foot's divider
    let end = y + M_ROW_H * SHOWN as i32;
    if app.dirty(R_LINE, 1) {
        lcd.fill(0, end, W, 2, BG);
    }
    // the foot: why the row is greyed (EDIT-7), or what hold 9 or 0 does
    let mut note = Buf::<48>::new();
    match app.greyed(GRID[cell as usize]) {
        Some(t) => {
            note.push(GRID[cell as usize].label().as_bytes());
            note.push(b": ");
            note.push(t.as_bytes());
        }
        None if !app.slots[a as usize].on_channel() => note.push(b"Hold 9 saves it as a channel"),
        None => note.push(b"Hold 0 jumps to the home channel"),
    }
    app.menu_help_text(lcd, y, note.as_bytes(), b"", gone.as_bytes());
}

/// The line under the edit grid: top, bottom, baseline (the RM-08's under its taller cells).
const NOTE: (i32, i32, i32) = if LARGE { (205, 220, 217) } else { (190, 207, 202) };

/// [`other_slots`] on a landscape screen: in a column from x (to the screen's right edge), from y, each slot on
/// `lines` lines (2 or 3): its frequency with its letter, then its channel name and state (3: each on its own).
#[inline(always)]
pub(crate) fn other_slots_in(app: &mut App, lcd: &mut impl Panel, live: &ferrite_core::msg::LiveAll, x: i32, y: i32, lines: i32) {
    let a = app.active;
    let wd = W - 6 - x;
    for (k, s) in [(a + 1) % 3, (a + 2) % 3].into_iter().enumerate() {
        let f = w::freq3(app.label(s, app.shown_freq(s, live)));
        let sl = &app.slots[s as usize];
        let lv = &live.slots[s as usize];
        let (mut t1, mut t2) = (Buf::<32>::new(), Buf::<24>::new());
        if lv.scanning {
            let _ = uwrite!(t1, "{}", crate::slot::band_name(lv.freq));
            let _ = uwrite!(t2, "{} hits", lv.hits);
        } else {
            if let Some(c) = sl.ch.filter(|_| sl.on_channel()) {
                t1.push(c.name());
            }
            let (st, _) = app.state(s, live);
            t2.push(st.as_bytes());
        }
        if lines < 3 && !t1.is_empty() {
            t1.push(" \u{b7} ".as_bytes());
            t1.push(t2.as_bytes());
            t2.clear();
        }
        if app.dirty(R_LINE + k, Mix::new().h(&s).h(&f).h(&t1).h(&t2).get()) {
            // two lines: tight, so both slots fit beside the channel editor's name and frequency
            let (lh, gap) = if lines < 3 { (14, 2) } else { (16, 6) };
            let y = y + k as i32 * (lines * lh + gap);
            ferrite_ui::canvas::banded(lcd, x, y, wd, lines * lh + 2, BG, |lcd| {
                w::badge(lcd, x, y, s, false, BG);
                lcd.text4_rows(x + 18, y + 12, w::fit(f.as_bytes(), &BODY, wd - 18), &BODY, SUB, BG, y, y + lh);
                for (i, t) in [t1.as_bytes(), t2.as_bytes()].into_iter().enumerate().filter(|(_, t)| !t.is_empty()) {
                    let b = y + 12 + lh * (1 + i as i32);
                    lcd.text4_rows(x, b, w::fit(t, &BODY, wd), &BODY, SUB, BG, b - 12, b + lh - 12);
                }
            });
        }
    }
}

/// The other two slots under an editor, one line each (HomeEdit, HomeEditCh).
pub(crate) fn other_slots(app: &mut App, lcd: &mut impl Panel, live: &ferrite_core::msg::LiveAll) {
    let a = app.active;
    // The other two slots, one line each.
    for (k, s) in [(a + 1) % 3, (a + 2) % 3].into_iter().enumerate() {
        let mut t = Buf::<48>::new();
        t.push(w::freq3(app.label(s, app.shown_freq(s, live))).as_bytes());
        let sl = &app.slots[s as usize];
        let lv = &live.slots[s as usize];
        if lv.scanning {
            let _ = uwrite!(t, " \u{b7} {} \u{b7} {} hits", crate::slot::band_name(lv.freq), lv.hits);
        } else {
            if let Some(c) = sl.ch.filter(|_| sl.on_channel()) {
                t.push(" \u{b7} ".as_bytes());
                t.push(c.name());
            }
            let (st, _) = app.state(s, live);
            t.push(" \u{b7} ".as_bytes());
            t.push(st.as_bytes());
        }
        if app.dirty(R_LINE + k, Mix::new().h(&s).h(&t).get()) {
            let y = 268 + k as i32 * 17;
            w::badge(lcd, 7, y, s, false, BG);
            // DISP-31: never into the hint bar's line (y 300): the second line's box reached it, and each scan hit
            // erased it
            let y1 = (y + 16).min(w::HINT_Y);
            w::field(lcd, 21, 4, y - 1, y1, y + 11, b"", const { &w::st(&BODY, SUB, BG, Align::Left) });
            // a long channel name with its state ("443.475 · Club repeater · paused", 224 px) is cut on purpose, with "…"
            w::field(lcd, 25, W - 29, y - 1, y1, y + 11, w::fit(t.as_bytes(), &BODY, W - 29), const { &w::st(&BODY, SUB, BG, Align::Left) });
        }
    }
}
