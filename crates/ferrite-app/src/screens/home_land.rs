//! Home on a landscape screen (the RM-08's 320 x 240, a mobile; the parked mock-up in ~/Code/rm08/mock): two slots as
//! equal rows, each with its frequency (or channel name) large, and the third as one line along the bottom. The keys
//! are home's own ([`super::home`]); only the drawing differs. [`super::home`]'s render hands over here when the
//! screen is wider than tall, a constant, so the RT-950's build never has this code.
//!
//! The rows are A and B, C the strip; while C is active it takes B's row and B the strip, so the active slot always
//! has a row (the portrait's large card). Each row is drawn whole, off-screen in bands (DISP-25), when anything on it
//! changed. Mode and power sit at a fixed size and place at the row's right, under the state, so a long name never
//! shrinks them. Along a row's bottom, the S-meter (the large card's bars, HOME-6, with the held peak) and the tone
//! and shift at the right; only the segments that change are drawn, as on the large card.
//!
//! The layouts (HOME-3): watch (0) is the rows; watch + activity (2) is the rows too, each with its last minute in
//! the meter's place (a bar per 1.2 s heard, as the portrait cards have them); single + scope (1) has its own page
//! ([`single`]): the active slot with its settings, the S-meter and the scope strip, the other two a line each.
//!
//! A slot in the broadcast band shows its station (BCR-26): the frequency in MHz with the stereo pilot under it, the
//! RDS text beside it, the signal on the FM scale. The APRS slot (APRS-17) has the large card's facts in its row (the
//! counts, the newest stations or the unread messages, our last beacon's fate and the beacon row) and, as the strip,
//! the small card's (its line, its fact or the beacon's countdown). An off slot's row is powered down (HOME-15.2).

use super::shared::*;
use super::Cx;
use crate::aprs::Holder;
use crate::aprs_card::AprsCard;
use crate::chan::ChannelStore;
use crate::slot::{self, card_tone, mode_chip, shift_chip, shift_text, STEPS};
use crate::App;
use ferrite_core::freq::Freq10;
use ferrite_core::msg::{ModeLive, SCOPE_BARS, SLOTS};
use ferrite_ui::assets::*;
use ferrite_ui::canvas;
use ferrite_ui::font4::Font4;
use ferrite_ui::gfx::*;
use ferrite_ui::panel::W;
use ferrite_ui::text::Buf;
use ferrite_ui::widgets as w;

/// The strip's height, along the hint bar.
const STRIP_H: i32 = 24;
/// The rows: from under the status bar to the strip, 2 px apart.
const ROW_TOP: i32 = w::SBAR_H + 2;
pub(crate) const ROW_H: i32 = (w::HINT_Y - STRIP_H - ROW_TOP - 4) / 2;
/// The right column: the state, then mode and power, at a fixed place.
pub(crate) const RIGHT_X: i32 = W - 96;
/// The meter (or the last minute) along a row's bottom: its left edge and its top below the row's; the large card's
/// bars sized for the row, 6 px on an 8 px pitch (160 px), so the tone and shift have the rest.
pub(crate) const METER_X: i32 = 12;
pub(crate) const METER_Y: i32 = ROW_H - 13;
pub(crate) const METER_SEG: i32 = 6;
const METER_W: i32 = w::METER_SEGS as i32 * (METER_SEG + 2);
/// The tone and shift, right of the meter to the row's edge.
pub(crate) const INFO_X: i32 = METER_X + METER_W + 8;
/// The single + scope page's meter: its left edge and top.
pub(crate) const SINGLE_METER: (i32, i32) = (8, 136);

/// The slot along the bottom while `active` is: C, or B while C is active.
#[inline(always)]
pub(crate) fn strip_slot(active: u8) -> u8 {
    if active == 2 {
        1
    } else {
        2
    }
}

/// Slot `s`'s place while `active` is: (y, height) of its row (A first), or of the strip.
#[inline(always)]
pub(crate) fn place(s: u8, active: u8) -> (i32, i32) {
    if s == strip_slot(active) {
        (w::HINT_Y - STRIP_H, STRIP_H)
    } else {
        (ROW_TOP + (s > 0) as i32 * (ROW_H + 2), ROW_H)
    }
}

/// A box over home went (the quick menu, HOME-17; a shortcut's popup, HOME-8): the rows (and the strip) it covered
/// are marked new, so the render that follows draws each whole in bands, straight from the box to home (DISP-25).
/// The rows and the strip fill the content area under the status bar's 2 px gap, so nothing else is under a box.
/// False on the single + scope page and Low Power Mode's: the caller repaints its own way.
#[inline(always)] // only in the landscape render: nothing of it in a portrait build
pub(crate) fn uncover(app: &mut App, (y, h): (i32, i32)) -> bool {
    if !matches!(app.home_layout(), 0 | 2) {
        return false; // single + scope, Low Power Mode's page
    }
    let a = app.active.min(SLOTS as u8 - 1);
    for s in 0..SLOTS as u8 {
        let (ry, rh) = place(s, a);
        if ry < y + h && ry + rh + 2 > y {
            let p = s as usize;
            app.drawn.hash[R_FRAME + p] = 0;
            app.drawn.hash[R_SUB + p] = 0;
            app.drawn.meter[p] = None;
        }
    }
    true
}

/// What a row's bottom shows at the left: the S-meter (lit segments, colour on, held peak) or the last minute
/// (watch + activity). With 0 7 3 1 dBm (SQL-12.3) the level is a number on the state's tag, the bars stay.
#[derive(Clone, Copy)]
enum Sub {
    Bars(u8, bool, u8),
    Act(u32),
    None,
}

/// A row's header: the head text (the holder's word first on the APRS slot), the state, the reading on its tag (S
/// or dBm), the clarifier or the APRS priority beside it and its colour, a wide state (a tone hint, a long state) in
/// place of the state; the tag's box, as wide as the widest reading so a new reading redraws the tag alone.
struct Head {
    head: Buf<32>,
    aprs: bool,
    state: &'static str,
    sc: u16,
    sig: Buf<12>,
    clr: Buf<16>,
    clr_c: u16,
    wide: Buf<24>,
    tag_w: i32,
}

impl Head {
    /// The state is a tag (RX, TX, MON, WFM; muted while receiving the RX tag), drawn in its own box at the right.
    #[inline(always)]
    fn tagged(&self) -> bool {
        self.wide.is_empty() && matches!(self.state, "RX" | "TX" | "MON" | "WFM" | "RX muted")
    }
}

/// The header's rows (the tag's box), the main part's (the frequency or name, mode and power) and the bottom's.
const HEAD_Y: (i32, i32) = (4, 23);
const MAIN_Y: (i32, i32) = (23, ROW_H - 18);

pub(super) fn render(app: &mut App, lcd: &mut canvas::Band, cx: &Cx<impl ChannelStore>) {
    if app.home_layout() == 1 {
        return single(app, lcd, cx);
    }
    rows(app, lcd, cx, u8::MAX);
}

/// The rows and the strip; `only` one slot's (the drive view's strip, [`super::home_drive`]), u8::MAX all.
#[inline(always)] // only in the landscape render: nothing of it in a portrait build
pub(super) fn rows(app: &mut App, lcd: &mut canvas::Band, cx: &Cx<impl ChannelStore>, only: u8) {
    let act = app.home_layout() == 2;
    let dbm = app.set.smeter_dbm;
    let a = app.active.min(SLOTS as u8 - 1);
    // DISP-29: the active slot's row first, where the eye goes (after SLOT), then the others in order
    let order: [u8; SLOTS] = [a, (a == 0) as u8, 2 - (a == 2) as u8];
    for s in order {
        if only != u8::MAX && s != only {
            continue;
        }
        let p = s as usize;
        // HOME-13: while the knob turns only the active slot's row follows; the others wait in place
        if s != a && app.held(R_FRAME + p) {
            continue;
        }
        let (y, h) = place(s, a);
        let in_strip = s == strip_slot(a);
        let live = cx.live;
        let lv = live.slots[p];
        let (state, sc) = app.state(s, live);
        let kind = super::home::card_kind(app, s);
        let active = s == a;
        let cfg = *app.slots[p].cfg();
        // The header (HOME-4, HOME-5): a split's TX frequency in the band's place; the clarifier (VFO-22) or who
        // wins the shared chip (APRS-21) beside the state; a tone hint (TSRCH-13) or a long state in its place.
        let mut head = Buf::<32>::new();
        app.head_text(s, live, cx.store, &mut head);
        if cfg.split && !lv.scanning && kind == 0 {
            let n = head.as_bytes().iter().position(|&c| c == b' ').unwrap_or(head.len());
            let mut hd = Buf::<32>::new();
            hd.push(&head.as_bytes()[..n]);
            hd.push(" \u{b7} TX ".as_bytes());
            hd.push(slot::mhz3(cfg.offset.max(0) as Freq10).as_bytes());
            head = hd;
        }
        let aprs = app.aprs_slot(s);
        let tagged = matches!(state, "RX" | "TX" | "MON" | "WFM");
        let (mut clr, mut clr_c) = (Buf::<16>::new(), AMBER);
        if let Some((t, ab)) = app.aprs_priority().filter(|_| aprs) {
            clr.set(t.as_bytes());
            clr_c = if ab { AMBER } else { SUB };
        } else if app.slots[p].clar != 0 && !lv.scanning && (tagged || state == "idle") {
            slot::clar_text(app.slots[p].clar, &mut clr);
        }
        let mut wide = Buf::<24>::new();
        if wide_state(state, &lv, cfg.rx_tone, &mut wide) {
        } else if state.len() > 8 && state != "RX muted" {
            wide.set(state.as_bytes());
        }
        // the reading on the tag while the squelch is open (SQL-12.3: dBm when 0 7 3 1 says so)
        let sig = match () {
            _ if !lv.squelch_open || kind != 0 => Buf::new(),
            _ if dbm => w::dbm_text(lv.rssi),
            _ => Buf::from(w::s_text(lv.rssi).as_bytes()),
        };
        // (muted while receiving, "Muted" too, between the reading and the RX tag)
        let muted_w = if state == "RX muted" { text4_width(b"Muted", &UI_12) + 6 } else { 0 };
        let tag_w = text4_width(if dbm { b"-127 dBm".as_slice() } else { b"+60" }, &UI_12B) + 6 + muted_w + text4_width(b"MON", &UI_12B) + 10;
        let hd = Head { head, aprs, state, sc, sig, clr, clr_c, wide, tag_w };
        // The main parts: the name or frequency, mode, tone, shift, power; a scan's hits and last hit (HOME-4.1).
        let name = app.card_name(s, live, cx.store);
        // HOME-19: the channel's distance and direction right of the small frequency (only under a name, in a row)
        let pl = if name.is_empty() || in_strip { Buf::new() } else { super::home::place(app, s, live, cx.store) };
        let shown = app.shown_freq(s, live);
        let f = app.label(s, shown);
        let (mut mode, mut tone, mut shift) = (Buf::<16>::new(), Buf::<16>::new(), Buf::<16>::new());
        mode_chip(&cfg, &mut mode);
        card_tone(&cfg, &mut tone);
        shift_chip(&cfg, &mut shift); // as the large card's chip: R while reversed, SPLIT (the header has its TX)
        let mut power = Buf::<16>::from(super::transmit::power_name(app, s).as_bytes());
        let mut pc = if super::transmit::tx_block(app, s).is_some() { AMBER } else { TEXT };
        let mut info = two(tone.as_bytes(), shift.as_bytes(), W - 12 - INFO_X);
        if lv.scanning {
            power.clear();
            let _ = ufmt::uwrite!(power, "{} hits", lv.hits);
            pc = TEXT;
            info.clear();
            if lv.hits > 0 && lv.last_hit != shown {
                info.push(b"last ");
                let hn = app.hit_name(s, live, cx.store);
                if hn.is_empty() {
                    info.push(w::freq3(lv.last_hit).as_bytes());
                } else {
                    info.push(hn.as_bytes());
                }
            }
        }
        // the broadcast's report (BCR-26) and the APRS slot's texts (APRS-17), when the slot shows them
        let bc = (kind == 2).then(|| super::home::bcast_shown(app, live, s));
        let fm = fm_text(app, s);
        let ak = if kind == 1 { app.aprs_card_as(cx.store.data(), !in_strip) } else { None };
        let border = if state == "TX" {
            RED
        } else if active {
            BLUE
        } else if state == "RX" || state == "RX muted" {
            GREEN
        } else {
            LINE
        };
        // The row's bottom: the meter or the last minute (none on the strip, an off slot or the APRS slot).
        let sub = if in_strip || kind == 3 || kind == 1 {
            Sub::None
        } else if act {
            Sub::Act(app.radio.act[p])
        } else if let Some(b) = &bc {
            let heard = app.bcast_heard(live) && app.bcast_slot() == Some(s);
            Sub::Bars((b.1 as u32 * w::METER_SEGS as u32 / 70).min(w::METER_SEGS as u32) as u8, heard, 0)
        } else {
            let lit = w::meter_level(lv.rssi);
            Sub::Bars(lit, lv.squelch_open, app.meter_peak(s, live, lit))
        };
        // A slot's own row is drawn by its parts (the header, its tag, the main part with the bottom right, the
        // bottom left), each when it changed; the strip and the other kinds whole when anything on them did.
        let plain = kind == 0 && !in_strip;
        // (the border with them: a new border is a new row, drawn whole, as the portrait's cards after SLOT)
        // (the strip's badge too: its line and badge stay while only its texts change)
        let geom = Mix::new().h(&(s, y, kind, in_strip)).h(&(act, border)).h(&(in_strip && active)).get() | 1;
        let head_k = Mix::new().h(&hd.head).h(&(state, hd.clr, hd.wide)).h(&(hd.clr_c, active, hd.tag_w)).get();
        let tag_k = if hd.tagged() { Mix::new().h(&(state, hd.sig, sc)).get() } else { 0 };
        let main_k = Mix::new().h(&(name, f, mode, info)).h(&(power, pc, pl)).get();
        let key = if plain {
            geom
        } else {
            Mix::new()
                .h(&geom)
                .h(&(head_k, tag_k, main_k, border))
                .h(&fm)
                .h(&bc.as_ref().map(|b| ((b.0, b.3), (b.4, b.5, b.2))))
                .h(&ak.as_ref().map_or(0, aprs_key))
                .get()
        };
        let fresh = app.drawn.hash[R_FRAME + p] == 0 || app.drawn.card[p] != geom;
        if !fresh && plain {
            // the parts that changed, each in its own bands
            if app.dirty(R_INFO + p, tag_k) && hd.tagged() {
                canvas::banded(lcd, W - 12 - hd.tag_w, y + HEAD_Y.0, hd.tag_w, HEAD_Y.1 - HEAD_Y.0, SURFACE, |b| tag(b, y, &hd));
            }
            if app.dirty(R_HEAD + p, head_k) {
                let wd = if hd.tagged() { W - 16 - hd.tag_w - 4 } else { W - 16 };
                canvas::banded(lcd, 8, y + HEAD_Y.0, wd, HEAD_Y.1 - HEAD_Y.0, SURFACE, |b| header(b, y, s, active, &hd));
            }
            if app.dirty(R_FREQ + p, main_k) {
                canvas::banded(lcd, 8, y + MAIN_Y.0, W - 16, MAIN_Y.1 - MAIN_Y.0, SURFACE, |b| main(b, y, &name, f, &mode, &power, pc, &pl));
                canvas::banded(lcd, INFO_X, y + h - 18, W - 12 - INFO_X, 16, SURFACE, |b| bottom_right(b, y, h, &info));
            }
            draw_sub(app, lcd, p, y, sub);
            continue;
        }
        if !fresh && !app.dirty(R_FRAME + p, key) {
            draw_sub(app, lcd, p, y, sub); // a broadcast's signal
            continue;
        }
        // a row with the 2 px gap under it; the strip ends at the hint bar. The strip drawn before, the same slot
        // with the same badge: only its texts' line (from the name to the state), not its line and badge again.
        let bh = if in_strip { h } else { h + 2 };
        let draw = |b: &mut canvas::Band| {
            b.fill(0, y, W, bh, BG);
            if in_strip {
                match &ak {
                    Some(k) => aprs_line(b, y, s, &hd, k, active),
                    None => {
                        // a scan's hits and last hit, a broadcast's RDS text, else the header's text
                        let mut scan = Buf::<48>::new();
                        if lv.scanning {
                            scan.push(power.as_bytes());
                            if !info.is_empty() {
                                scan.push(" \u{b7} ".as_bytes());
                                scan.push(info.as_bytes());
                            }
                        }
                        let rest = match bc.as_ref().map(|b| &b.3) {
                            _ if lv.scanning => scan.as_bytes(),
                            Some(t) if !t.is_empty() => t.as_bytes(),
                            _ => hd.head.as_bytes(),
                        };
                        strip(b, y, s, &hd, &name, (kind == 2).then_some(&fm), rest, f, active)
                    }
                }
                return;
            }
            if kind == 3 {
                return off_row(b, y, h, s, active, &hd, &name, f);
            }
            b.fill_r(4, y, W - 8, h, 3, SURFACE);
            w::card_border(b, 4, y, W - 8, h, border, active, BG);
            header(b, y, s, active, &hd);
            if hd.tagged() {
                tag(b, y, &hd);
            }
            if let Some(k) = &ak {
                return aprs_row(b, y, f, k);
            }
            if let Some(bc) = &bc {
                bcast_row(b, y, h, &fm, &name, bc);
                return sub_now(b, p, y, sub);
            }
            main(b, y, &name, f, &mode, &power, pc, &pl);
            bottom_right(b, y, h, &info);
            sub_now(b, p, y, sub);
        };
        if in_strip && !fresh {
            canvas::banded_part(lcd, 28, y + 4, W - 38, 17, BG, draw); // (the badge and the line cut off: as they are)
        } else {
            canvas::banded(lcd, 0, y, W, bh, BG, draw);
        }
        // what the row shows now, as drawn
        app.drawn.card[p] = geom;
        app.drawn.hash[R_FRAME + p] = key;
        (app.drawn.hash[R_HEAD + p], app.drawn.hash[R_INFO + p], app.drawn.hash[R_FREQ + p]) = (head_k, tag_k, main_k);
        app.drawn.meter[p] = None;
        app.drawn.hash[R_SUB + p] = 0;
        match sub {
            Sub::Bars(lit, on, peak) => app.drawn.meter[p] = Some((lit, on, peak)),
            Sub::Act(act) => app.drawn.hash[R_SUB + p] = Mix::new().h(&act).get(),
            Sub::None => {}
        }
    }
}

/// A slot's own row, the main part: the frequency large, or a channel's name with its frequency under it (and the
/// channel's distance and direction right of that, HOME-19); mode and power (a scan's hits) at a fixed size and place
/// at the right, under the state.
#[inline(always)] // only in the landscape render: nothing of it in a portrait build
#[allow(clippy::too_many_arguments)]
fn main(b: &mut canvas::Band, y: i32, name: &Buf<16>, f: Freq10, mode: &Buf<16>, power: &Buf<16>, pc: u16, pl: &Buf<12>) {
    let main_w = RIGHT_X - 16;
    if name.is_empty() {
        w::freq(b, 12, 12 + main_w, y + 62, f, &DIG_46, &DIG_28, FREQ, SUB, SURFACE);
    } else {
        let nb = name.as_bytes();
        let font = if text4_width(nb, &NAME_26) <= main_w { &NAME_26 } else { &NAME_22 };
        w::field(b, 12, main_w, y + 23, y + 50, y + 47, w::fit(nb, font, main_w), &w::st(font, TEXT, SURFACE, Align::Left));
        w::freq(b, 12, 12 + 110, y + 66, f, &DIG_17, &DIG_17, SUB, SUB, SURFACE);
        super::home::place_field(b, RIGHT_X - 4, y + 52, y + MAIN_Y.1, y + 66, pl.as_bytes(), SURFACE);
    }
    w::field(b, RIGHT_X, W - 12 - RIGHT_X, y + 26, y + 44, y + 40, mode.as_bytes(), const { &w::st(&UI_15B, TEXT, SURFACE, Align::Right) });
    w::field(b, RIGHT_X, W - 12 - RIGHT_X, y + 44, y + 62, y + 58, power.as_bytes(), &w::st(&UI_15B, pc, SURFACE, Align::Right));
}

/// The tone and shift (a scan's last hit) at the bottom right, beside the meter.
#[inline(always)] // only in the landscape render: nothing of it in a portrait build
fn bottom_right(b: &mut canvas::Band, y: i32, h: i32, info: &Buf<36>) {
    w::field(b, INFO_X, W - 12 - INFO_X, y + h - 18, y + h - 2, y + h - 6, w::fit(info.as_bytes(), &UI_12, W - 12 - INFO_X), const { &w::st(&UI_12, SUB, SURFACE, Align::Right) });
}

/// The APRS card's texts in one hash: a change redraws the row (or the strip).
#[inline(always)] // only in the landscape render: nothing of it in a portrait build
fn aprs_key(k: &AprsCard) -> u32 {
    Mix::new()
        .h(&(k.right, k.line, k.next, k.soon))
        .h(&(k.countdown, k.right_warn, k.line_warn, k.next_warn))
        .h(&(k.next_timed, k.unread, k.unread_from, k.fate))
        .h(&(k.fate_warn, k.bottom, k.bottom_warn, k.fix_note))
        .h(&(k.power, k.rows_n, k.holder as u8))
        .any(&(k.counts, k.rows))
        .get()
}

/// A row's bottom left, only what changed since it was drawn: the segments that did, the last minute.
#[inline(always)] // only in the landscape render: nothing of it in a portrait build
fn draw_sub(app: &mut App, lcd: &mut canvas::Band, p: usize, y: i32, sub: Sub) {
    let my = y + METER_Y;
    match sub {
        Sub::Bars(lit, on, peak) => {
            let col = if on { GREEN } else { DIM };
            let old = app.drawn.meter[p].filter(|&(_, o, _)| o == on).map(|(l, _, k)| (l, k));
            if app.drawn.meter[p] != Some((lit, on, peak)) {
                w::meter_peak_sized(lcd, METER_X, my, METER_SEG, old, (lit, peak), col, SURFACE);
                app.drawn.meter[p] = Some((lit, on, peak));
            }
        }
        Sub::Act(act) => {
            if app.dirty(R_SUB + p, Mix::new().h(&act).get()) {
                sub_now(lcd, p, y, sub);
            }
        }
        Sub::None => {}
    }
}

/// A row's bottom left, whole, in the row's own bands (the bars) or alone (the last minute).
#[inline(always)] // only in the landscape render: nothing of it in a portrait build
fn sub_now(b: &mut canvas::Band, p: usize, y: i32, sub: Sub) {
    let my = y + METER_Y;
    match sub {
        Sub::Bars(lit, on, peak) => w::meter_peak_in(b, METER_X, my, METER_SEG, (lit, peak), if on { GREEN } else { DIM }),
        Sub::Act(act) => {
            // a bar per 1.2 s bucket heard, newest at the right, on a dotted baseline (as the portrait cards, on
            // the meter's 160 px: 3 px bars, 5 apart)
            let (by, bh) = (my - 2, 10);
            let n = super::activity::ACT_BUCKETS as i32;
            canvas::banded(b, METER_X, by, n * 5, bh, SURFACE, |b| {
                for i in 0..n {
                    let x = METER_X + (n - 1 - i) * 5;
                    if act & 1 << i != 0 {
                        b.fill(x, by, 3, bh, w::slot_colour(p as u8));
                    } else {
                        b.fill(x, by + bh - 1, 2, 1, DIM);
                    }
                }
            });
        }
        Sub::None => {}
    }
}

/// A row's header: the letter, the head text, and at the right the state (a tag for RX, TX, MON and WFM with the
/// S reading; "Muted" with the RX tag while muted and receiving, HOME-15.3), the clarifier or APRS priority left of
/// it where it fits (the state wins, APRS-21).
#[inline(always)] // only in the landscape render: nothing of it in a portrait build
fn header(b: &mut canvas::Band, y: i32, s: u8, active: bool, hd: &Head) {
    const BASE: i32 = 18;
    w::badge(b, 12, y + 6, s, active, SURFACE);
    let state = hd.state;
    let mut rx = W - 12;
    if !hd.wide.is_empty() {
        let ww = text4_width(hd.wide.as_bytes(), &UI_12);
        w::field(b, rx - ww, ww, y + 5, y + 22, y + BASE, hd.wide.as_bytes(), &w::st(&UI_12, hd.sc, SURFACE, Align::Right));
        rx -= ww + 8;
    } else if hd.tagged() {
        rx -= hd.tag_w + 8; // the tag's box, drawn by [`tag`]
    } else if state != "idle" {
        let sw = text4_width(state.as_bytes(), &UI_12);
        w::field(b, rx - sw, sw, y + 5, y + 22, y + BASE, state.as_bytes(), &w::st(&UI_12, hd.sc, SURFACE, Align::Right));
        rx -= sw + 8;
    }
    // the head keeps at least 100 px (the holder's word, on the APRS slot); the clarifier or the priority only
    // where it fits beside it
    let hb = hd.head.as_bytes();
    let split = hb.windows(3).position(|x| x == " \u{b7}".as_bytes()).filter(|_| hd.aprs);
    let min_head = match split {
        Some(n) => text4_width(&hb[..n], &UI_12B),
        None => 100,
    };
    let cw = if hd.clr.is_empty() { 0 } else { text4_width(hd.clr.as_bytes(), &UI_12) };
    let show_clr = cw > 0 && hd.wide.is_empty() && rx - cw - 8 - 32 >= min_head;
    if show_clr {
        w::field(b, rx - cw, cw, y + 5, y + 22, y + BASE, hd.clr.as_bytes(), &w::st(&UI_12, hd.clr_c, SURFACE, Align::Right));
        rx -= cw + 8;
    }
    let hw = (rx - 32).max(0);
    match split {
        Some(n) => {
            // APRS-17: the holder bold in C's colour, " · VHF" as any header (gone beside the priority)
            let (word, rest) = hb.split_at(n);
            let rest = if show_clr { &b""[..] } else { rest };
            let ww = text4_width(word, &UI_12B).min(hw);
            w::field(b, 32, ww, y + 5, y + 22, y + BASE, w::fit(word, &UI_12B, ww), const { &w::st(&UI_12B, VIOLET, SURFACE, Align::Left) });
            w::field(b, 32 + ww, hw - ww, y + 5, y + 22, y + BASE, w::fit(rest, &UI_12, hw - ww), const { &w::st(&UI_12, SUB, SURFACE, Align::Left) });
        }
        None => {
            w::field(b, 32, hw, y + 5, y + 22, y + BASE, w::fit(hb, &UI_12, hw), const { &w::st(&UI_12, SUB, SURFACE, Align::Left) });
        }
    }
}

/// HOME-15.2: an off slot's row, powered down: no surface, a dashed outline (dim; blue on the active slot), the
/// letter dim, a dim header naming what the slot is on with "Off" at its right, a big dim "OFF" and "\* turns it
/// back on" beside it.
#[allow(clippy::too_many_arguments)]
#[inline(always)] // only in the landscape render: nothing of it in a portrait build
fn off_row(b: &mut canvas::Band, y: i32, h: i32, s: u8, active: bool, hd: &Head, name: &Buf<16>, f: Freq10) {
    let line = if active { BLUE } else { DIM };
    let (x0, x1) = (4, W - 4);
    for i in (3..x1 - x0 - 3).step_by(7) {
        let n = 4.min(x1 - x0 - 3 - i);
        b.fill(x0 + i, y, n, 1, line);
        b.fill(x0 + i, y + h - 1, n, 1, line);
    }
    for j in (3..h - 3).step_by(7) {
        let n = 4.min(h - 3 - j);
        b.fill(x0, y + j, 1, n, line);
        b.fill(x1 - 1, y + j, 1, n, line);
    }
    // the letter, dim (as [`w::badge`] draws an outlined one)
    b.frame_r(12, y + 6, 13, 13, 1, DIM);
    b.text4_rows(15, y + 17, &[b'A' + s], &UI_12B, DIM, BG, y + 7, y + 18);
    let mut head = Buf::<48>::from(hd.head.as_bytes());
    head.push(" \u{b7} ".as_bytes());
    if name.is_empty() {
        head.push(slot::mhz3(f).as_bytes());
    } else {
        head.push(name.as_bytes());
    }
    let ow = text4_width(b"Off", &UI_12);
    let hw = W - 12 - ow - 8 - 32;
    w::field(b, 32, hw, y + 5, y + 22, y + 18, w::fit(head.as_bytes(), &UI_12, hw), const { &w::st(&UI_12, DIM, BG, Align::Left) });
    w::field(b, W - 12 - ow, ow, y + 5, y + 22, y + 18, b"Off", const { &w::st(&UI_12, SUB, BG, Align::Right) });
    let top = y + 60 - NAME_26.ascent as i32;
    w::field(b, 12, 120, top, top + NAME_26.line_h as i32, y + 60, b"OFF", const { &w::st(&NAME_26, DIM, BG, Align::Left) });
    w::field(b, 140, W - 152, y + 44, y + 64, y + 58, b"* turns it back on", const { &w::st(&UI_12, SUB, BG, Align::Right) });
}

/// "100.5": a broadcast slot's frequency in MHz (BCR-26).
#[inline(always)] // only in the landscape render: nothing of it in a portrait build
fn fm_text(app: &App, s: u8) -> Buf<8> {
    let mut fb = Buf::<8>::new();
    super::fm::fm_mhz((app.tuned_freq(s) / 1000) as u16, &mut fb);
    fb
}

/// "T 100.0  +5M": two values with two spaces between where they fit in `wd`, else one.
#[inline(always)] // only in the landscape render: nothing of it in a portrait build
fn two(a: &[u8], b: &[u8], wd: i32) -> Buf<36> {
    let mut t = Buf::<36>::new();
    for gap in [&b"  "[..], b" "] {
        t.clear();
        t.push(a);
        if !b.is_empty() {
            if !t.is_empty() {
                t.push(gap);
            }
            t.push(b);
        }
        if text4_width(t.as_bytes(), &UI_12) <= wd {
            break;
        }
    }
    t
}

/// A broadcast slot's row (BCR-26): the frequency in MHz at the compact size with the stereo pilot under it; beside
/// them the channel's name (BCR-26.9) over the RDS text, wrapped (or where the broadcast plays instead, BCR-22); the
/// SNR at the bottom right beside the signal's bars (the name has its place on a channel).
#[inline(always)] // only in the landscape render: nothing of it in a portrait build
fn bcast_row(b: &mut canvas::Band, y: i32, h: i32, fm: &Buf<8>, name: &Buf<16>, bc: &(bool, u8, u8, Buf<64>, bool, bool)) {
    let (stereo, rssi, snr, text, is_rt, note) = bc;
    let x2 = 12 + b.text4_rows(12, y + 48, fm.as_bytes(), &DIG_28, TEXT, SURFACE, y + 23, y + 50);
    b.text4(x2 + 4, y + 48, b"MHz", &UI_12B, SUB, SURFACE);
    if *stereo {
        let sw = text4_width(b"STEREO", &UI_12B) + 10;
        w::tag(b, 12 + sw, y + 52, b"STEREO", SUB, SURFACE);
    }
    let x = (x2 + 4 + 21 + 12).max(120);
    let wd = W - 12 - x;
    let mut top = y + 23;
    if !name.is_empty() {
        let nb = name.as_bytes();
        w::field(b, x, wd, top, top + 18, top + 14, w::fit(nb, &UI_15B, wd), const { &w::st(&UI_15B, TEXT, SURFACE, Align::Left) });
        top += 19;
    }
    let tb = text.as_bytes();
    let tc = if *note { DIM } else { TEXT };
    let bottom = y + h - 18;
    if tb.is_empty() {
        w::field(b, x, wd, top, top + 17, top + 13, b"No RDS", const { &w::st(&UI_12, DIM, SURFACE, Align::Left) });
    } else if *is_rt {
        w::wrap(b, x, wd, top, bottom, top + 12, 15, tb, &UI_12, tc, SURFACE);
    } else {
        w::field(b, x, wd, top, top + 20, top + 15, w::fit(tb, &UI_15B, wd), &w::st(&UI_15B, tc, SURFACE, Align::Left));
    }
    let mut snr_t = Buf::<16>::new();
    if *rssi > 0 && name.is_empty() {
        let _ = ufmt::uwrite!(snr_t, "SNR {} dB", snr);
    }
    w::field(b, INFO_X, W - 12 - INFO_X, bottom, y + h - 2, y + h - 6, snr_t.as_bytes(), const { &w::st(&UI_12, SUB, SURFACE, Align::Right) });
}

/// APRS-17.2: the APRS slot's row (the large card's facts): the frequency at the compact size with the counts at its
/// right ("3 heard · 11 /hr"; KISS its port, the pager its pages); the newest station with, beside it, the unread
/// messages in C's colour or the next station (KISS and Tracker: their line); our last beacon's fate (or a third
/// station) with the beacon row at the right ("Beacon in 5m", "no fix" in amber, the power).
#[inline(always)] // only in the landscape render: nothing of it in a portrait build
fn aprs_row(b: &mut canvas::Band, y: i32, f: Freq10, k: &AprsCard) {
    const HALF: i32 = (W - 24) / 2;
    let fb = slot::mhz3(f);
    let fw = text4_width(fb.as_bytes(), &DIG_26);
    b.text4_rows(12, y + 45, fb.as_bytes(), &DIG_26, TEXT, SURFACE, y + 23, y + 48);
    let (n, hr_n) = k.counts.unwrap_or_default();
    let tracker = k.holder == Holder::Beacon;
    let kiss = matches!(k.holder, Holder::Kiss | Holder::Pager);
    let (mut cnt, mut hr) = (Buf::<16>::new(), Buf::<16>::new());
    if kiss {
        cnt = k.right;
    } else if !tracker {
        let _ = ufmt::uwrite!(cnt, "{} heard", n);
        let _ = ufmt::uwrite!(hr, " \u{b7} {} /hr", hr_n);
    }
    let cw = text4_width(cnt.as_bytes(), &UI_12B);
    let mut hw = text4_width(hr.as_bytes(), &UI_12);
    if 12 + fw + 8 + cw + hw > W - 12 {
        (hr, hw) = (Buf::new(), 0);
    }
    w::field(b, W - 12 - hw - cw, cw, y + 28, y + 46, y + 42, cnt.as_bytes(), const { &w::st(&UI_12B, TEXT, SURFACE, Align::Left) });
    w::field(b, W - 12 - hw, hw, y + 28, y + 46, y + 42, hr.as_bytes(), const { &w::st(&UI_12, SUB, SURFACE, Align::Left) });
    // the station lines (KISS, the pager and Tracker: their line)
    let (l1, l2) = (y + 49, y + 66);
    let msg = k.unread > 0 && !tracker;
    if k.rows_n == 0 || kiss || tracker {
        let first: &[u8] = if kiss || tracker { k.line.as_bytes() } else { b"Nothing heard yet" };
        let wd = if msg { HALF - 4 } else { W - 24 };
        w::field(b, 12, wd, l1, l1 + 17, l1 + 13, w::fit(first, &UI_12, wd), const { &w::st(&UI_12, SUB, SURFACE, Align::Left) });
    } else {
        station(b, 12, HALF - 4, l1, &k.rows[0], true);
    }
    let x2 = 12 + HALF + 4;
    if msg {
        let mut mt = Buf::<32>::new();
        if k.holder == Holder::Pager {
            let _ = ufmt::uwrite!(mt, "{} new page{}", k.unread, if k.unread == 1 { "" } else { "s" });
        } else {
            let _ = ufmt::uwrite!(mt, "{} new from {}", k.unread, super::lists::Txt(k.unread_from.as_bytes()));
        }
        w::envelope(b, x2, l1 + 4, VIOLET);
        w::field(b, x2 + 18, W - 12 - x2 - 18, l1, l1 + 17, l1 + 13, w::fit(mt.as_bytes(), &UI_12, W - 12 - x2 - 18), const { &w::st(&UI_12, VIOLET, SURFACE, Align::Left) });
    } else if k.rows_n > 1 && !kiss && !tracker {
        station(b, x2, W - 12 - x2, l1, &k.rows[1], false);
    }
    // the beacon row at the right ("no fix" amber left of the power), the fate (or a third station) left of it
    let pw = k.power.as_bytes();
    let pw_w = text4_width(pw, &UI_12);
    let nb: &[u8] = if k.fix_note { b"no fix" } else { b"" };
    let nw = text4_width(nb, &UI_12);
    let bt = k.bottom.as_bytes();
    let bw = text4_width(bt, &UI_12).min(120);
    let bc = if k.bottom_warn { AMBER } else { SUB };
    let mut x = W - 12 - pw_w;
    w::field(b, x, pw_w, l2, l2 + 17, l2 + 13, pw, const { &w::st(&UI_12, SUB, SURFACE, Align::Right) });
    if nw > 0 {
        x -= nw + 6;
        w::field(b, x, nw, l2, l2 + 17, l2 + 13, nb, const { &w::st(&UI_12, AMBER, SURFACE, Align::Left) });
    }
    x -= bw + 8;
    w::field(b, x, bw, l2, l2 + 17, l2 + 13, w::fit(bt, &UI_12, bw), &w::st(&UI_12, bc, SURFACE, Align::Left));
    let third = if msg { 1 } else { 2 };
    let lw = x - 8 - 12;
    if !k.fate.is_empty() && (!kiss || k.holder == Holder::Pager) {
        let fc = if k.fate_warn { AMBER } else { SUB };
        w::field(b, 12, lw, l2, l2 + 17, l2 + 13, w::fit(k.fate.as_bytes(), &UI_12, lw), &w::st(&UI_12, fc, SURFACE, Align::Left));
    } else if !kiss && !tracker && k.rows_n > third {
        station(b, 12, lw, l2, &k.rows[third as usize], false);
    }
}

/// APRS-17.2.2: a station on the APRS row: the call (the newest bold), its age, and at the right the distance and
/// bearing or "via digi", in `wd` from `x`.
#[inline(always)] // only in the landscape render: nothing of it in a portrait build
fn station(b: &mut canvas::Band, x: i32, wd: i32, y0: i32, r: &crate::aprs_card::Row, newest: bool) {
    let (f, c): (&'static Font4, u16) = if newest { (&UI_12B, TEXT) } else { (&UI_12, SUB) };
    let base = y0 + 13;
    let call = w::fit(r.call.as_bytes(), f, 74);
    let cw = text4_width(call, f);
    w::field(b, x, cw, y0, y0 + 17, base, call, &w::st(f, c, SURFACE, Align::Left));
    let aw = text4_width(r.age.as_bytes(), &UI_12).min(wd - cw - 6).max(0);
    w::field(b, x + cw + 6, aw, y0, y0 + 17, base, w::fit(r.age.as_bytes(), &UI_12, aw), const { &w::st(&UI_12, SUB, SURFACE, Align::Left) });
    let rx = x + cw + 6 + aw + 6;
    let rw = x + wd - rx;
    if rw > 0 {
        w::field(b, rx, rw, y0, y0 + 17, base, w::fit(r.right.as_bytes(), &UI_12, rw), const { &w::st(&UI_12, SUB, SURFACE, Align::Right) });
    }
}

/// A row's state tag at the header's right, in its box, with the reading left of it while the squelch is open:
/// "S7 RX" (with 0 7 3 1 dBm "-93 dBm RX"), "TX", "MON"; muted while receiving "S7 Muted RX", the tag green
/// (HOME-15.3).
#[inline(always)] // only in the landscape render: nothing of it in a portrait build
fn tag(b: &mut canvas::Band, y: i32, hd: &Head) {
    let (st, c) = if hd.state == "RX muted" { ("RX", GREEN) } else { (hd.state, hd.sc) };
    let mut tx = W - 12 - w::tag(b, W - 12, y + 5, st.as_bytes(), c, SURFACE) - 6;
    if hd.state == "RX muted" {
        // HOME-15.3: "Muted" in amber right before the RX tag
        let mw = text4_width(b"Muted", &UI_12);
        tx -= mw;
        w::field(b, tx, mw, y + 5, y + 22, y + 18, b"Muted", const { &w::st(&UI_12, AMBER, SURFACE, Align::Left) });
        tx -= 6;
    }
    let x0 = W - 12 - hd.tag_w;
    let rw = tx - x0;
    w::field(b, x0, rw, y + 5, y + 22, y + 18, hd.sig.as_bytes(), &w::st(&UI_12B, c, SURFACE, Align::Right));
}


/// The strip's right: the state ("Muted" left of RX while both), nothing while idle; its width.
#[inline(always)] // only in the landscape render: nothing of it in a portrait build
fn strip_state(b: &mut canvas::Band, y: i32, hd: &Head) -> i32 {
    let state = hd.state;
    if state == "idle" && hd.wide.is_empty() {
        return 0;
    }
    let t: &[u8] = if !hd.wide.is_empty() { hd.wide.as_bytes() } else if state == "RX muted" { b"RX" } else { state.as_bytes() };
    let c = if state == "RX muted" { GREEN } else { hd.sc };
    let tw = text4_width(t, &UI_12B);
    w::field(b, W - 10 - tw, tw, y + 4, y + 21, y + 17, t, &w::st(&UI_12B, c, BG, Align::Right));
    if state == "RX muted" {
        let mw = text4_width(b"Muted", &UI_12);
        w::field(b, W - 10 - tw - 6 - mw, mw, y + 4, y + 21, y + 17, b"Muted", const { &w::st(&UI_12, AMBER, BG, Align::Left) });
        return tw + 6 + mw;
    }
    tw
}

/// The slot along the bottom: its letter, its name or frequency (a broadcast's MHz), then `rest` (its header, a
/// scan's hits and last hit, a broadcast's RDS text), its state.
#[allow(clippy::too_many_arguments)]
#[inline(always)] // only in the landscape render: nothing of it in a portrait build
fn strip(b: &mut canvas::Band, y: i32, s: u8, hd: &Head, name: &Buf<16>, fm: Option<&Buf<8>>, rest: &[u8], f: Freq10, active: bool) {
    b.fill(0, y, W, 1, LINE);
    w::badge(b, 8, y + 4, s, active, BG);
    let mut what = if !name.is_empty() {
        Buf::<16>::from(name.as_bytes())
    } else if let Some(m) = fm {
        Buf::<16>::from(m.as_bytes())
    } else {
        Buf::<16>::from(w::freq3(f).as_bytes())
    };
    if fm.is_some() && name.is_empty() {
        what.push(b" MHz");
    }
    let ww = text4_width(what.as_bytes(), &UI_12B);
    w::field(b, 28, ww, y + 4, y + 21, y + 17, what.as_bytes(), const { &w::st(&UI_12B, TEXT, BG, Align::Left) });
    let sw = strip_state(b, y, hd);
    let hx = 28 + ww + 10;
    let room = W - 10 - sw - 10 - hx;
    if room > 0 {
        w::field(b, hx, room, y + 4, y + 21, y + 17, w::fit(rest, &UI_12, room), const { &w::st(&UI_12, SUB, BG, Align::Left) });
    }
}

/// The APRS slot along the bottom (APRS-17, the small card's facts): its letter, the holder in C's colour, its fact
/// ("14 heard") or, with beacons beside APRS mode or KISS, their countdown ("Beacon in 5m", APRS-17.2.1), the small
/// card's line in what is left ("Last VE7ABC-9 · 2 min"), and the state at the right while it isn't idle.
#[inline(always)] // only in the landscape render: nothing of it in a portrait build
fn aprs_line(b: &mut canvas::Band, y: i32, s: u8, hd: &Head, k: &AprsCard, active: bool) {
    b.fill(0, y, W, 1, LINE);
    w::badge(b, 8, y + 4, s, active, BG);
    let holder = k.holder.name().as_bytes();
    let hw = text4_width(holder, &UI_12B);
    w::field(b, 28, hw, y + 4, y + 21, y + 17, holder, const { &w::st(&UI_12B, VIOLET, BG, Align::Left) });
    let sw = strip_state(b, y, hd);
    // the fact, or the beacon's countdown
    let next_here = k.holder != Holder::Beacon && !k.next.is_empty();
    let mut fact = Buf::<24>::new();
    let (fc, ff): (u16, &'static Font4) = if next_here {
        if k.next_timed {
            fact.push(if k.next.as_bytes() == b"soon" { b"Beacon ".as_slice() } else { b"Beacon in " });
        }
        fact.push(k.soon.as_bytes());
        (if k.next_warn { AMBER } else { VIOLET }, &UI_12)
    } else {
        if k.countdown {
            fact.push(b"Beacon in ");
        }
        fact.push(k.right.as_bytes());
        (if k.right_warn { AMBER } else if k.countdown { VIOLET } else { TEXT }, &UI_12B)
    };
    // the fact first (the holder's own: "14 heard", "1 page", the countdown), then the line in what is left
    let fw = text4_width(fact.as_bytes(), ff);
    let fx = 28 + hw + 10;
    w::field(b, fx, fw, y + 4, y + 21, y + 17, fact.as_bytes(), &w::st(ff, fc, BG, Align::Left));
    let hx = fx + fw + 10;
    let room = W - 10 - sw - if sw > 0 { 10 } else { 0 } - hx;
    if room > 0 {
        let lc = if k.line_warn { AMBER } else { SUB };
        let mut l = k.line.as_bytes();
        if text4_width(l, &UI_12) > room {
            l = l.strip_prefix(b"Last ").unwrap_or(l);
        }
        w::field(b, hx, room, y + 4, y + 21, y + 17, w::fit(l, &UI_12, room), &w::st(&UI_12, lc, BG, Align::Left));
    }
}

/// Single + scope in landscape (HOME-3, HomeB): the active slot's header, its frequency large with mode and power
/// at the right, four settings in a row (tone, step, offset, squelch; a broadcast's RDS text in their place), the
/// S-meter with its reading, the scope strip, and the other two slots on one line, a half each. The regions are
/// the portrait page's (1-13), so leaving for it or coming back draws the page whole.
#[inline(always)] // only in the landscape render: nothing of it in a portrait build
fn single(app: &mut App, lcd: &mut canvas::Band, cx: &Cx<impl ChannelStore>) {
    const MAIN: (i32, i32) = (42, 94);
    const CELLS: i32 = 96;
    const MY: i32 = SINGLE_METER.1;
    const STRIP: (i32, i32) = (148, 30);
    const OTHERS: i32 = 199;
    let live = cx.live;
    let a = app.active;
    let lv = live.slots[a as usize];
    let f = app.shown_freq(a, live);
    let fl = app.label(a, f);
    let (state, sc) = app.state(a, live);
    let mut ht = Buf::<24>::new();
    if wide_state(state, &lv, app.slots[a as usize].cfg().rx_tone, &mut ht) {
    } else if state.len() > 8 && state != "RX muted" {
        ht.set(state.as_bytes());
    }
    let mut h = Buf::<32>::new();
    app.head_text(a, live, cx.store, &mut h);
    // (the reading is right of the meter, as on the portrait page)
    if app.dirty(1, Mix::new().h(&a).h(&h).h(&state).h(&ht).get()) {
        canvas::banded(lcd, 0, 22, W, 20, BG, |lcd| {
            w::badge(lcd, 8, 25, a, true, BG);
            let r: &[u8] = if !ht.is_empty() { ht.as_bytes() } else if state == "idle" { b"" } else { state.as_bytes() };
            let rw = text4_width(r, &UI_12B) + 10 + if state == "RX muted" { 40 } else { 0 };
            let hw = W - 8 - rw - 8 - 26;
            w::field(lcd, 26, hw, 22, 40, 36, w::fit(h.as_bytes(), &UI_12, hw), const { &w::st(&UI_12, SUB, BG, Align::Left) });
            if !ht.is_empty() {
                w::field(lcd, 26 + hw, W - 8 - 26 - hw, 22, 40, 36, ht.as_bytes(), &w::st(&UI_12, sc, BG, Align::Right));
            } else if matches!(state, "RX" | "TX" | "MON" | "WFM" | "RX muted") {
                let st = if state == "RX muted" { "RX" } else { state };
                let tw = w::tag(lcd, W - 8, 24, st.as_bytes(), if state == "RX muted" { GREEN } else { sc }, BG);
                if state == "RX muted" {
                    w::field(lcd, 26 + hw, W - 8 - tw - 4 - 26 - hw, 22, 40, 36, b"Muted", const { &w::st(&UI_12, AMBER, BG, Align::Right) });
                }
            } else if state != "idle" {
                w::field(lcd, 26 + hw, W - 8 - 26 - hw, 22, 40, 36, state.as_bytes(), &w::st(&UI_12, sc, BG, Align::Right));
            }
        });
    }
    let bcast = super::home::card_kind(app, a) == 2;
    let cfg = app.tuned_cfg(a);
    let (mut mode, mut pw) = (Buf::<16>::new(), Buf::<16>::new());
    mode_chip(&cfg, &mut mode);
    pw.set(super::transmit::power_name(app, a).as_bytes());
    let pc = if super::transmit::tx_block(app, a).is_some() { AMBER } else { TEXT };
    let name = app.card_name(a, live, cx.store);
    // HOME-19: the channel's distance and direction right of the small frequency (only under a name)
    let pl = if name.is_empty() { Buf::new() } else { super::home::place(app, a, live, cx.store) };
    let (ps, rt, rssi, snr, stereo) = match live.mode {
        ModeLive::Fm { ps, rt, rssi, snr, stereo, .. } if bcast && app.bcast_slot() == Some(a) && app.radio.fm_on => (ps, rt, rssi, snr, stereo),
        _ => ([b' '; 8], [0; 64], 0, 0, false),
    };
    // The main line: the frequency large (a broadcast's too, as the portrait page), or a channel's name with its frequency under it;
    // mode and power (a broadcast's stereo pilot) at the right.
    if app.dirty(2, Mix::new().h(&(fl, name, mode, pw)).h(&(pc, bcast, stereo, pl)).get()) {
        canvas::banded(lcd, 0, MAIN.0, W, MAIN.1 - MAIN.0, BG, |lcd| {
            let mw = RIGHT_X - 16;
            if name.is_empty() {
                w::freq(lcd, 8, 8 + mw, 86, fl, &DIG_46, &DIG_28, FREQ, SUB, BG);
            } else {
                let nb = name.as_bytes();
                let font = if text4_width(nb, &NAME_26) <= mw { &NAME_26 } else { &NAME_22 };
                w::field(lcd, 8, mw, 43, 74, 70, w::fit(nb, font, mw), &w::st(font, TEXT, BG, Align::Left));
                w::freq(lcd, 8, 8 + 110, 92, fl, &DIG_17, &DIG_17, SUB, SUB, BG);
                super::home::place_field(lcd, RIGHT_X - 4, 78, 94, 92, pl.as_bytes(), BG);
            }
            if bcast {
                if stereo {
                    w::tag(lcd, W - 8, 48, b"STEREO", SUB, BG);
                }
            } else {
                w::field(lcd, RIGHT_X, W - 8 - RIGHT_X, 46, 66, 62, mode.as_bytes(), const { &w::st(&UI_15B, TEXT, BG, Align::Right) });
                w::field(lcd, RIGHT_X, W - 8 - RIGHT_X, 68, 88, 84, pw.as_bytes(), &w::st(&UI_15B, pc, BG, Align::Right));
            }
        });
    }
    // The settings, label over value (HOME-4): tone, step, offset, squelch; a broadcast's RDS text instead.
    if app.dirty(13, Mix::new().h(&bcast).get()) {
        lcd.fill(0, CELLS, W, MY - 6 - CELLS, BG);
        app.drawn.hash[3..9].fill(0);
    }
    if bcast {
        let text = crate::bcast::rds_text(&ps, &rt);
        if app.dirty(3, Mix::new().h(&text).h(&2u8).get()) {
            canvas::banded(lcd, 8, CELLS, W - 16, MY - 6 - CELLS, BG, |lcd| {
                let t: &[u8] = if text.is_empty() { b"No RDS" } else { text };
                w::wrap(lcd, 8, W - 16, CELLS, MY - 6, CELLS + 13, 15, t, &UI_12, if text.is_empty() { DIM } else { TEXT }, BG);
            });
        }
    } else {
        let mut v = [Buf::<16>::new(), Buf::<16>::new(), Buf::<16>::new(), Buf::<16>::new()];
        card_tone(&cfg, &mut v[0]);
        if v[0].is_empty() {
            v[0].set(b"None");
        }
        let st = STEPS[cfg.step as usize % STEPS.len()].1;
        match st.strip_suffix(" kHz") {
            Some(k) => {
                v[1].set(k.as_bytes());
                v[1].push(b"k");
            }
            None => v[1].set(st.as_bytes()),
        }
        shift_text(&cfg, false, &mut v[2]);
        if v[2].is_empty() {
            v[2].set(b"Simplex");
        }
        let mut sq = Buf::<16>::new();
        app.item_text(crate::slot::Item::Squelch, false, &mut sq);
        v[3] = sq;
        const LABELS: [&str; 4] = ["Tone", "Step", "Offset", "Squelch"];
        const CW: i32 = (W - 16) / 4;
        for (i, l) in LABELS.iter().enumerate() {
            let x = 8 + i as i32 * CW;
            if app.dirty(3 + i, Mix::new().h(&v[i]).get()) {
                w::field(lcd, x, CW - 4, CELLS, CELLS + 16, CELLS + 12, l.as_bytes(), const { &w::st(&UI_12, SUB, BG, Align::Left) });
                w::field(lcd, x, CW - 4, CELLS + 16, CELLS + 34, CELLS + 30, w::fit(v[i].as_bytes(), &UI_12B, CW - 4), const { &w::st(&UI_12B, TEXT, BG, Align::Left) });
            }
        }
    }
    // The S-meter and its reading at its right (a broadcast's signal on the FM scale, with the SNR).
    let (lit, on) = if bcast {
        ((rssi as u32 * w::METER_SEGS as u32 / 70).min(w::METER_SEGS as u32) as u8, app.bcast_heard(live) && app.bcast_slot() == Some(a))
    } else {
        (w::meter_level(lv.rssi), lv.squelch_open)
    };
    for o in (0..SLOTS).filter(|&o| o != a as usize) {
        app.drawn.meter[o] = None;
    }
    let dbm = app.set.smeter_dbm && !bcast;
    let mut reading = Buf::<16>::new();
    if !bcast && !dbm {
        reading.set(w::s_text(lv.rssi).as_bytes());
    }
    let mx = SINGLE_METER.0;
    if dbm {
        app.drawn.meter[a as usize] = None;
        let t = w::dbm_text(lv.rssi);
        if app.dirty(9, Mix::new().h(&t).h(&on).h(&true).get()) {
            w::field(lcd, mx, W - 16, MY - 6, MY + 12, MY + 8, t.as_bytes(), &w::st(&UI_15B, if on { GREEN } else { TEXT }, BG, Align::Left));
        }
    } else {
        let peak = if bcast { 0 } else { app.meter_peak(a, live, lit) };
        let old = app.drawn.meter[a as usize].filter(|&(_, o, _)| o == on).map(|(l, _, k)| (l, k));
        if app.drawn.meter[a as usize] != Some((lit, on, peak)) {
            if old.is_none() {
                // what the dBm number left above and below the bars (the bars' own band paints their rows)
                lcd.fill(mx, MY - 6, 200, 6, BG);
                lcd.fill(mx, MY + 8, 200, 4, BG);
            }
            w::meter_peak(lcd, mx, MY, old, (lit, peak), if on { GREEN } else { DIM }, BG);
            app.drawn.meter[a as usize] = Some((lit, on, peak));
        }
        if app.dirty(9, Mix::new().h(&reading).h(&bcast).get()) {
            w::field(lcd, 216, W - 8 - 216, MY - 6, MY + 12, MY + 8, reading.as_bytes(), const { &w::st(&UI_12B, TEXT, BG, Align::Right) });
        }
    }
    // The scope strip (from the sweep the tick keeps running); it and the other slots wait while the knob turns.
    let (centre, bars) = match live.mode {
        ModeLive::Scope { centre, bars, .. } => (centre, bars),
        _ => (f, [0; SCOPE_BARS]),
    };
    if bcast {
        // BCR-26.7: no strip on the broadcast slot: in its place the meter's dBuV scale and the signal with the SNR
        let mut sig = Buf::<24>::new();
        if rssi > 0 {
            let _ = ufmt::uwrite!(sig, "{} dBuV \u{b7} SNR {} dB", rssi, snr);
        }
        // (its hash's low bit clear: the strip, back, blanks its box first, as after `scope::strip_off`)
        if app.dirty(10, Mix::new().h(&sig).h(&3u8).get() & !3 | 2) {
            canvas::banded(lcd, 0, STRIP.0, W, OTHERS - STRIP.0, BG, |lcd| {
                for (i, t) in ["0", "10", "20", "30", "40", "50", "60"].iter().enumerate() {
                    lcd.text4_rows(mx + i as i32 * 200 / 7, STRIP.0 + 12, t.as_bytes(), &UI_12, SUB, BG, STRIP.0, STRIP.0 + 16);
                }
                w::field(lcd, 8, W - 16, STRIP.0 + 20, STRIP.0 + 38, STRIP.0 + 34, sig.as_bytes(), const { &w::st(&UI_12, SUB, BG, Align::Left) });
            });
        }
    } else if !app.held(10) {
        if app.strip_blocked() {
            let note: &[u8] = if app.aprs_slot(a) {
                b"Scope off: APRS listens"
            } else if a == crate::aprs::APRS_SLOT && app.pager_on() {
                b"Scope off: Pager listens"
            } else {
                b""
            };
            super::scope::strip_off(app, lcd, 10, STRIP.0, STRIP.1, note);
        } else if app.strip_paused {
            super::scope::strip_off(app, lcd, 10, STRIP.0, STRIP.1, b"Scope paused");
        } else {
            super::scope::strip(app, lcd, 10, STRIP.0, STRIP.1, centre, super::layouts::STRIP_STEP, &bars[..super::scope::STRIP_BARS]);
        }
    }
    // The other two slots on one line, a half each: the letter, the frequency and what it is on, the state.
    for (i, o) in (0..SLOTS as u8).filter(|&o| o != a).enumerate() {
        let (st, c) = app.state(o, live);
        let holder = app.aprs_slot(o).then(|| app.aprs_holder()).flatten();
        let (st, c) = if holder.is_some() && app.radio.mode == super::activity::Mode::Strip { ("paused", AMBER) } else { (st, c) };
        let st = if st.len() > 9 { "relay" } else { st };
        // the frequency and what it is on: the APRS slot's holder (APRS-15.3), a channel's name, else the band
        let sl = app.slot(o);
        let mut t = Buf::<40>::new();
        t.push(w::freq3(app.label(o, app.shown_freq(o, live))).as_bytes());
        t.push(" \u{b7} ".as_bytes());
        match (holder, sl.ch.filter(|_| sl.on_channel())) {
            (Some(h), _) => t.push(h.name().as_bytes()),
            (None, Some(ch)) => t.push(ch.name()),
            (None, None) => t.push(crate::slot::band_name(sl.freq()).as_bytes()),
        }
        let x = i as i32 * (W / 2);
        if !app.held(11 + i) && app.dirty(11 + i, Mix::new().h(&o).h(&t).h(&st).get()) {
            canvas::banded(lcd, x, OTHERS, W / 2, 20, BG, |lcd| {
                w::badge(lcd, x + 8, OTHERS + 3, o, false, BG);
                let sw = if st == "idle" { 0 } else { text4_width(st.as_bytes(), &UI_12) };
                let tw = W / 2 - 28 - sw - 12;
                w::field(lcd, x + 28, tw, OTHERS, OTHERS + 19, OTHERS + 15, w::fit(t.as_bytes(), &UI_12, tw), const { &w::st(&UI_12, TEXT, BG, Align::Left) });
                if sw > 0 {
                    w::field(lcd, x + W / 2 - 8 - sw, sw, OTHERS, OTHERS + 19, OTHERS + 15, st.as_bytes(), &w::st(&UI_12, c, BG, Align::Right));
                }
            });
        }
    }
}
