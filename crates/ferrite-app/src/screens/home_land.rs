//! Home on a landscape screen (the RM-08's 320 x 240, a mobile; the parked mock-up in ~/Code/rm08/mock): A and B as
//! two equal rows, each with its frequency (or channel name) large, and C as one line along the bottom. The keys are
//! home's own ([`super::home`]); only the drawing differs. [`super::home`]'s render hands over here when the screen
//! is wider than tall, a constant, so the RT-950's build never has this code.
//!
//! Each row is drawn whole, off-screen in bands (DISP-25), when anything on it changed. Mode and power sit at a
//! fixed size and place at the row's right, under the state, so a long name never shrinks them.

use super::shared::*;
use super::Cx;
use crate::chan::ChannelStore;
use crate::slot::{card_tone, mode_chip, shift_text};
use crate::App;
use ferrite_core::msg::SLOTS;
use ferrite_ui::assets::*;
use ferrite_ui::canvas;
use ferrite_ui::gfx::*;
use ferrite_ui::panel::W;
use ferrite_ui::text::Buf;
use ferrite_ui::widgets as w;

/// The C strip's height, along the hint bar.
const STRIP_H: i32 = 24;
/// A and B: from under the status bar to the strip, 2 px apart.
const ROW_TOP: i32 = w::SBAR_H + 2;
const ROW_H: i32 = (w::HINT_Y - STRIP_H - ROW_TOP - 4) / 2;
/// The right column: the state, then mode and power, at a fixed place.
const RIGHT_X: i32 = W - 96;

/// The rows' places: (y, height) of A and B; C is the strip.
#[inline(always)]
fn row(s: u8) -> (i32, i32) {
    if s < 2 {
        (ROW_TOP + s as i32 * (ROW_H + 2), ROW_H)
    } else {
        (w::HINT_Y - STRIP_H, STRIP_H)
    }
}

pub(super) fn render(app: &mut App, lcd: &mut canvas::Band, cx: &Cx<impl ChannelStore>) {
    for s in 0..SLOTS as u8 {
        let (y, h) = row(s);
        // everything the row shows, so one hash says whether it changed
        let live = cx.live;
        let lv = live.slots[s as usize];
        let (state, sc) = app.state(s, live);
        let mut head = Buf::<32>::new();
        app.head_text(s, live, cx.store, &mut head);
        let name = app.card_name(s, live, cx.store);
        let f = app.label(s, app.shown_freq(s, live));
        let cfg = *app.slots[s as usize].cfg();
        let (mut mode, mut tone, mut shift) = (Buf::<16>::new(), Buf::<16>::new(), Buf::<16>::new());
        mode_chip(&cfg, &mut mode);
        card_tone(&cfg, &mut tone);
        shift_text(&cfg, false, &mut shift);
        let power = super::transmit::power_name(app, s);
        let blocked = super::transmit::tx_block(app, s).is_some();
        let kind = super::home::card_kind(app, s);
        let sig = if lv.squelch_open { w::s_text(lv.rssi) } else { Buf::new() };
        let active = s == app.active;
        let key = Mix::new()
            .h(&s)
            .h(&state)
            .h(&head)
            .h(&name)
            .h(&f)
            .h(&mode)
            .h(&tone)
            .h(&shift)
            .h(&power)
            .h(&blocked)
            .h(&kind)
            .h(&sig)
            .h(&active)
            .get();
        if !app.dirty(R_FRAME + s as usize, key) {
            continue;
        }
        let border = if state == "TX" {
            RED
        } else if state == "RX" || state == "RX muted" {
            GREEN
        } else if active {
            BLUE
        } else {
            LINE
        };
        canvas::banded(lcd, 0, y, W, h + 2, BG, |b| {
            b.fill(0, y, W, h + 2, BG);
            if s == 2 {
                strip(b, y, s, state, sc, &head, &name, f, active);
                return;
            }
            b.fill_r(4, y, W - 8, h, 3, SURFACE);
            w::card_border(b, 4, y, W - 8, h, border, active, BG);
            // Header: the letter, VFO/CH and band or zone; the state at the right.
            w::badge(b, 12, y + 6, s, active, SURFACE);
            w::field(b, 32, RIGHT_X - 40, y + 5, y + 22, y + 18, w::fit(head.as_bytes(), &UI_12, RIGHT_X - 40), const { &w::st(&UI_12, SUB, SURFACE, Align::Left) });
            if matches!(state, "RX" | "TX" | "MON" | "WFM") {
                let t = if sig.is_empty() { Buf::<12>::from(state.as_bytes()) } else { tagged(state, &sig) };
                w::tag(b, W - 12, y + 5, t.as_bytes(), sc, SURFACE);
            } else if state != "idle" {
                w::field(b, RIGHT_X, W - 12 - RIGHT_X, y + 5, y + 22, y + 18, state.as_bytes(), &w::st(&UI_12, sc, SURFACE, Align::Right));
            }
            if kind == 3 {
                w::field(b, 12, RIGHT_X - 20, y + 30, y + 60, y + 52, b"Off", const { &w::st(&UI_15B, DIM, SURFACE, Align::Left) });
                return;
            }
            // The main line: the frequency large, or a channel's name with its frequency under it.
            let main_w = RIGHT_X - 16;
            if name.is_empty() {
                w::freq(b, 12, 12 + main_w, y + 64, f, &DIG_46, &DIG_28, FREQ, SUB, SURFACE);
            } else {
                let nb = name.as_bytes();
                let font = if text4_width(nb, &NAME_26) <= main_w { &NAME_26 } else { &NAME_22 };
                w::field(b, 12, main_w, y + 24, y + 54, y + 49, w::fit(nb, font, main_w), &w::st(font, TEXT, SURFACE, Align::Left));
                w::freq(b, 12, 12 + 110, y + 72, f, &DIG_17, &DIG_17, SUB, SUB, SURFACE);
            }
            // Mode and power: fixed size and place, under the state.
            w::field(b, RIGHT_X, W - 12 - RIGHT_X, y + 28, y + 46, y + 42, mode.as_bytes(), const { &w::st(&UI_15B, TEXT, SURFACE, Align::Right) });
            let pc = if blocked { AMBER } else { TEXT };
            w::field(b, RIGHT_X, W - 12 - RIGHT_X, y + 48, y + 66, y + 62, power.as_bytes(), &w::st(&UI_15B, pc, SURFACE, Align::Right));
            // Tone and shift along the bottom (beside a channel's frequency).
            let mut info = Buf::<32>::new();
            info.push(tone.as_bytes());
            if !shift.is_empty() {
                if !info.is_empty() {
                    info.push(b"  ");
                }
                info.push(shift.as_bytes());
            }
            let ix = if name.is_empty() { 12 } else { 130 };
            w::field(b, ix, W - 12 - ix, y + h - 18, y + h - 2, y + h - 6, w::fit(info.as_bytes(), &UI_12, W - 12 - ix), const { &w::st(&UI_12, SUB, SURFACE, Align::Right) });
        });
    }
}

/// "RX S7": the state tag with the signal.
#[inline(always)] // only in the landscape render: nothing of it in a portrait build
fn tagged(state: &str, sig: &Buf<4>) -> Buf<12> {
    let mut t = Buf::<12>::new();
    t.push(state.as_bytes());
    t.push(b" ");
    t.push(sig.as_bytes());
    t
}

/// C along the bottom: its letter, its header, its name or frequency, its state.
#[allow(clippy::too_many_arguments)]
#[inline(always)] // only in the landscape render: nothing of it in a portrait build
fn strip(b: &mut canvas::Band, y: i32, s: u8, state: &str, sc: u16, head: &Buf<32>, name: &Buf<16>, f: u32, active: bool) {
    b.fill(0, y, W, 1, LINE);
    w::badge(b, 8, y + 4, s, active, BG);
    let what = if name.is_empty() { w::freq3(f) } else { Buf::<12>::from(name.as_bytes()) };
    let ww = text4_width(what.as_bytes(), &UI_12B);
    w::field(b, 28, ww, y + 4, y + 21, y + 17, what.as_bytes(), const { &w::st(&UI_12B, TEXT, BG, Align::Left) });
    let sw = if state == "idle" { 0 } else { text4_width(state.as_bytes(), &UI_12B) };
    let hx = 28 + ww + 10;
    let room = W - 10 - sw - 10 - hx;
    if room > 0 {
        w::field(b, hx, room, y + 4, y + 21, y + 17, w::fit(head.as_bytes(), &UI_12, room), const { &w::st(&UI_12, SUB, BG, Align::Left) });
    }
    if sw > 0 {
        w::field(b, W - 10 - sw, sw, y + 4, y + 21, y + 17, state.as_bytes(), &w::st(&UI_12B, sc, BG, Align::Right));
    }
}
