//! Edit in place (hold SLOT; manual chapters 6 and 9, EDIT-1 to EDIT-7; HomeEdit mock-up): the active slot's
//! settings as a 3 x 3 grid, arrows pick, the knob changes at once. On a channel, hold SLOT opens the channel
//! version instead ([`super::chedit`]: zone, name, frequency and 12 settings).

use super::nav::Dest;
use super::shared::*;
use super::{Cx, Hints, View};
use crate::chan::ChannelStore;
use crate::hints;
use crate::keys::{KeyEvent, Press};
use crate::slot::GRID;
use crate::{App, Screen, EDIT_IDLE_MS};
use ferrite_core::keys::Key;
use ferrite_ui::assets::*;
use ferrite_ui::fonts::*;
use ferrite_ui::gfx::*;
use ferrite_ui::panel::{Panel, W};
use ferrite_ui::text::Buf;
use ferrite_ui::widgets as w;
use ufmt::uwrite;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Edit {
    /// The focused cell, 0-8, row by row.
    pub cell: u8,
}

// The drawing, one file per UI (ui/UI-LAYERS.md). Its contract: `list_key` and `hints_override` (the RM-08's grid
// is a list: its own arrows and hints), `render`.
super::layout!("edit");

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
        if layout::list_key(app, cell, e) {
            return; // the layout's own keys (the RM-08's list)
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
        layout::render(self, app, lcd, cx);
    }

    fn hints(self, app: &App) -> Hints {
        if let Some(h) = layout::hints_override(app) {
            return h;
        }
        // Four pairs don't fit at 12 px where the mock-ups' smaller text has them; the knob always stays named
        // (MENU-16) and "* Undo" takes a place while it is offered (EDIT-4, MENU-22).
        if app.undo.is_some() {
            hints!("Knob" "Change", "*" "Undo", "BACK" "Done")
        } else {
            hints!(ARROWS "Pick", "Knob" "Change", "BACK" "Done")
        }
    }
}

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
