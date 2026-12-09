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
use ferrite_ui::fonts::*;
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
pub(crate) const METER_SEG: i32 = if LARGE { 4 } else { 6 }; // Large: room beside it for the bigger tone and shift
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
    if !app.drive_view() {
        return m_uncover(app, (y, h)); // the mobile face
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
const HEAD_Y: (i32, i32) = if LARGE { (3, 27) } else { (4, 23) };
const MAIN_Y: (i32, i32) = (HEAD_Y.1, ROW_H - 18);
/// A row's header text: its box (top, bottom) and baseline, below the row's top.
const LH: (i32, i32, i32) = if LARGE { (4, 26, 21) } else { (5, 22, 18) };

pub(super) fn render(app: &mut App, lcd: &mut canvas::Band, cx: &Cx<impl ChannelStore>) {
    if app.home_layout() == 1 {
        return single(app, lcd, cx);
    }
    mobile(app, lcd, cx);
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
        let muted_w = if state == "RX muted" { text4_width(b"Muted", &BODY) + 6 } else { 0 };
        let tag_w = text4_width(if dbm { b"-127 dBm".as_slice() } else { b"+60" }, &BODY_B) + 6 + muted_w + text4_width(b"MON", &BODY_B) + 10;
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
        let (t, bt, bb) = if LARGE { (27, 52, 50) } else { (23, 50, 47) };
        w::field(b, 12, main_w, y + t, y + bt, y + bb, w::fit(nb, font, main_w), &w::st(font, TEXT, SURFACE, Align::Left));
        w::freq(b, 12, 12 + 110, y + 66, f, &DIG_17, &DIG_17, SUB, SUB, SURFACE);
        super::home::place_field(b, RIGHT_X - 4, y + 52, y + MAIN_Y.1, y + 66, pl.as_bytes(), SURFACE);
    }
    w::field(b, RIGHT_X, W - 12 - RIGHT_X, y + 26, y + 44, y + 40, mode.as_bytes(), const { &w::st(&TITLE, TEXT, SURFACE, Align::Right) });
    w::field(b, RIGHT_X, W - 12 - RIGHT_X, y + 44, y + 62, y + 58, power.as_bytes(), &w::st(&TITLE, pc, SURFACE, Align::Right));
}

/// The tone and shift (a scan's last hit) at the bottom right, beside the meter.
#[inline(always)] // only in the landscape render: nothing of it in a portrait build
fn bottom_right(b: &mut canvas::Band, y: i32, h: i32, info: &Buf<36>) {
    let (b1, bb) = if LARGE { (1, 4) } else { (2, 6) };
    w::field(b, INFO_X, W - 12 - INFO_X, y + h - 18, y + h - b1, y + h - bb, w::fit(info.as_bytes(), &BODY, W - 12 - INFO_X), const { &w::st(&BODY, SUB, SURFACE, Align::Right) });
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
    const BASE: i32 = LH.2;
    w::badge(b, 12, y + LH.0 + 1, s, active, SURFACE);
    let state = hd.state;
    let mut rx = W - 12;
    if !hd.wide.is_empty() {
        let ww = text4_width(hd.wide.as_bytes(), &BODY);
        w::field(b, rx - ww, ww, y + LH.0, y + LH.1, y + BASE, hd.wide.as_bytes(), &w::st(&BODY, hd.sc, SURFACE, Align::Right));
        rx -= ww + 8;
    } else if hd.tagged() {
        rx -= hd.tag_w + 8; // the tag's box, drawn by [`tag`]
    } else if state != "idle" {
        let sw = text4_width(state.as_bytes(), &BODY);
        w::field(b, rx - sw, sw, y + LH.0, y + LH.1, y + BASE, state.as_bytes(), &w::st(&BODY, hd.sc, SURFACE, Align::Right));
        rx -= sw + 8;
    }
    // the head keeps at least 100 px (the holder's word, on the APRS slot); the clarifier or the priority only
    // where it fits beside it
    let hb = hd.head.as_bytes();
    let split = hb.windows(3).position(|x| x == " \u{b7}".as_bytes()).filter(|_| hd.aprs);
    let min_head = match split {
        Some(n) => text4_width(&hb[..n], &BODY_B),
        None => 100,
    };
    let cw = if hd.clr.is_empty() { 0 } else { text4_width(hd.clr.as_bytes(), &BODY) };
    let show_clr = cw > 0 && hd.wide.is_empty() && rx - cw - 8 - 32 >= min_head;
    if show_clr {
        w::field(b, rx - cw, cw, y + LH.0, y + LH.1, y + BASE, hd.clr.as_bytes(), &w::st(&BODY, hd.clr_c, SURFACE, Align::Right));
        rx -= cw + 8;
    }
    let hw = (rx - 32).max(0);
    match split {
        Some(n) => {
            // APRS-17: the holder bold in C's colour, " · VHF" as any header (gone beside the priority)
            let (word, rest) = hb.split_at(n);
            let rest = if show_clr { &b""[..] } else { rest };
            let ww = text4_width(word, &BODY_B).min(hw);
            w::field(b, 32, ww, y + LH.0, y + LH.1, y + BASE, w::fit(word, &BODY_B, ww), const { &w::st(&BODY_B, VIOLET, SURFACE, Align::Left) });
            w::field(b, 32 + ww, hw - ww, y + LH.0, y + LH.1, y + BASE, w::fit(rest, &BODY, hw - ww), const { &w::st(&BODY, SUB, SURFACE, Align::Left) });
        }
        None => {
            w::field(b, 32, hw, y + LH.0, y + LH.1, y + BASE, w::fit(hb, &BODY, hw), const { &w::st(&BODY, SUB, SURFACE, Align::Left) });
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
    let (lx, lb) = if LARGE { (4, 15) } else { (3, 11) };
    b.frame_r(12, y + 6, w::BADGE, w::BADGE, 1, DIM);
    b.text4_rows(12 + lx, y + 6 + lb, &[b'A' + s], &BODY_B, DIM, BG, y + 7, y + 5 + w::BADGE);
    let mut head = Buf::<48>::from(hd.head.as_bytes());
    head.push(" \u{b7} ".as_bytes());
    if name.is_empty() {
        head.push(slot::mhz3(f).as_bytes());
    } else {
        head.push(name.as_bytes());
    }
    let ow = text4_width(b"Off", &BODY);
    let hw = W - 12 - ow - 8 - 32;
    w::field(b, 32, hw, y + LH.0, y + LH.1, y + LH.2, w::fit(head.as_bytes(), &BODY, hw), const { &w::st(&BODY, DIM, BG, Align::Left) });
    w::field(b, W - 12 - ow, ow, y + LH.0, y + LH.1, y + LH.2, b"Off", const { &w::st(&BODY, SUB, BG, Align::Right) });
    let top = y + 60 - NAME_26.ascent as i32;
    w::field(b, 12, 120, top, top + NAME_26.line_h as i32, y + 60, b"OFF", const { &w::st(&NAME_26, DIM, BG, Align::Left) });
    w::field(b, 140, W - 152, y + 44, y + 64, y + 58, b"* turns it back on", const { &w::st(&BODY, SUB, BG, Align::Right) });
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
        if text4_width(t.as_bytes(), &BODY) <= wd {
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
    b.text4(x2 + 4, y + 48, b"MHz", &BODY_B, SUB, SURFACE);
    if *stereo {
        let sw = text4_width(b"STEREO", &BODY_B) + 10;
        w::tag(b, 12 + sw, y + 52, b"STEREO", SUB, SURFACE);
    }
    let x = (x2 + 4 + 21 + 12).max(120);
    let wd = W - 12 - x;
    let mut top = y + 23;
    if !name.is_empty() {
        let nb = name.as_bytes();
        w::field(b, x, wd, top, top + 18, top + 14, w::fit(nb, &TITLE, wd), const { &w::st(&TITLE, TEXT, SURFACE, Align::Left) });
        top += 19;
    }
    let tb = text.as_bytes();
    let tc = if *note { DIM } else { TEXT };
    let bottom = y + h - 18;
    if tb.is_empty() {
        w::field(b, x, wd, top, top + 17, top + 13, b"No RDS", const { &w::st(&BODY, DIM, SURFACE, Align::Left) });
    } else if *is_rt {
        w::wrap(b, x, wd, top, bottom, top + 12, 15, tb, &BODY, tc, SURFACE);
    } else {
        w::field(b, x, wd, top, top + 20, top + 15, w::fit(tb, &TITLE, wd), &w::st(&TITLE, tc, SURFACE, Align::Left));
    }
    let mut snr_t = Buf::<16>::new();
    if *rssi > 0 && name.is_empty() {
        let _ = ufmt::uwrite!(snr_t, "SNR {} dB", snr);
    }
    w::field(b, INFO_X, W - 12 - INFO_X, bottom, y + h - 2, y + h - 6, snr_t.as_bytes(), const { &w::st(&BODY, SUB, SURFACE, Align::Right) });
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
    let cw = text4_width(cnt.as_bytes(), &BODY_B);
    let mut hw = text4_width(hr.as_bytes(), &BODY);
    if 12 + fw + 8 + cw + hw > W - 12 {
        (hr, hw) = (Buf::new(), 0);
    }
    w::field(b, W - 12 - hw - cw, cw, y + 28, y + 46, y + 42, cnt.as_bytes(), const { &w::st(&BODY_B, TEXT, SURFACE, Align::Left) });
    w::field(b, W - 12 - hw, hw, y + 28, y + 46, y + 42, hr.as_bytes(), const { &w::st(&BODY, SUB, SURFACE, Align::Left) });
    // the station lines (KISS, the pager and Tracker: their line)
    let (l1, l2) = (y + 49, y + 66);
    let msg = k.unread > 0 && !tracker;
    if k.rows_n == 0 || kiss || tracker {
        let first: &[u8] = if kiss || tracker { k.line.as_bytes() } else { b"Nothing heard yet" };
        let wd = if msg { HALF - 4 } else { W - 24 };
        w::field(b, 12, wd, l1, l1 + 17, l1 + 13, w::fit(first, &BODY, wd), const { &w::st(&BODY, SUB, SURFACE, Align::Left) });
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
        w::field(b, x2 + 18, W - 12 - x2 - 18, l1, l1 + 17, l1 + 13, w::fit(mt.as_bytes(), &BODY, W - 12 - x2 - 18), const { &w::st(&BODY, VIOLET, SURFACE, Align::Left) });
    } else if k.rows_n > 1 && !kiss && !tracker {
        station(b, x2, W - 12 - x2, l1, &k.rows[1], false);
    }
    // the beacon row at the right ("no fix" amber left of the power), the fate (or a third station) left of it
    let pw = k.power.as_bytes();
    let pw_w = text4_width(pw, &BODY);
    let nb: &[u8] = if k.fix_note { b"no fix" } else { b"" };
    let nw = text4_width(nb, &BODY);
    let bt = k.bottom.as_bytes();
    let bw = text4_width(bt, &BODY).min(120);
    let bc = if k.bottom_warn { AMBER } else { SUB };
    let mut x = W - 12 - pw_w;
    w::field(b, x, pw_w, l2, l2 + 17, l2 + 13, pw, const { &w::st(&BODY, SUB, SURFACE, Align::Right) });
    if nw > 0 {
        x -= nw + 6;
        w::field(b, x, nw, l2, l2 + 17, l2 + 13, nb, const { &w::st(&BODY, AMBER, SURFACE, Align::Left) });
    }
    x -= bw + 8;
    w::field(b, x, bw, l2, l2 + 17, l2 + 13, w::fit(bt, &BODY, bw), &w::st(&BODY, bc, SURFACE, Align::Left));
    let third = if msg { 1 } else { 2 };
    let lw = x - 8 - 12;
    if !k.fate.is_empty() && (!kiss || k.holder == Holder::Pager) {
        let fc = if k.fate_warn { AMBER } else { SUB };
        w::field(b, 12, lw, l2, l2 + 17, l2 + 13, w::fit(k.fate.as_bytes(), &BODY, lw), &w::st(&BODY, fc, SURFACE, Align::Left));
    } else if !kiss && !tracker && k.rows_n > third {
        station(b, 12, lw, l2, &k.rows[third as usize], false);
    }
}

/// APRS-17.2.2: a station on the APRS row: the call (the newest bold), its age, and at the right the distance and
/// bearing or "via digi", in `wd` from `x`.
#[inline(always)] // only in the landscape render: nothing of it in a portrait build
fn station(b: &mut canvas::Band, x: i32, wd: i32, y0: i32, r: &crate::aprs_card::Row, newest: bool) {
    let (f, c): (&'static Font4, u16) = if newest { (&BODY_B, TEXT) } else { (&BODY, SUB) };
    let base = y0 + 13;
    let call = w::fit(r.call.as_bytes(), f, 74);
    let cw = text4_width(call, f);
    w::field(b, x, cw, y0, y0 + 17, base, call, &w::st(f, c, SURFACE, Align::Left));
    let aw = text4_width(r.age.as_bytes(), &BODY).min(wd - cw - 6).max(0);
    w::field(b, x + cw + 6, aw, y0, y0 + 17, base, w::fit(r.age.as_bytes(), &BODY, aw), const { &w::st(&BODY, SUB, SURFACE, Align::Left) });
    let rx = x + cw + 6 + aw + 6;
    let rw = x + wd - rx;
    if rw > 0 {
        w::field(b, rx, rw, y0, y0 + 17, base, w::fit(r.right.as_bytes(), &BODY, rw), const { &w::st(&BODY, SUB, SURFACE, Align::Right) });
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
        let mw = text4_width(b"Muted", &BODY);
        tx -= mw;
        w::field(b, tx, mw, y + 5, y + 22, y + 18, b"Muted", const { &w::st(&BODY, AMBER, SURFACE, Align::Left) });
        tx -= 6;
    }
    let x0 = W - 12 - hd.tag_w;
    let rw = tx - x0;
    w::field(b, x0, rw, y + 5, y + 22, y + 18, hd.sig.as_bytes(), &w::st(&BODY_B, c, SURFACE, Align::Right));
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
    let tw = text4_width(t, &BODY_B);
    w::field(b, W - 10 - tw, tw, y + 4, y + 21, y + 17, t, &w::st(&BODY_B, c, BG, Align::Right));
    if state == "RX muted" {
        let mw = text4_width(b"Muted", &BODY);
        w::field(b, W - 10 - tw - 6 - mw, mw, y + 4, y + 21, y + 17, b"Muted", const { &w::st(&BODY, AMBER, BG, Align::Left) });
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
    let ww = text4_width(what.as_bytes(), &BODY_B);
    w::field(b, 28, ww, y + 4, y + 21, y + 17, what.as_bytes(), const { &w::st(&BODY_B, TEXT, BG, Align::Left) });
    let sw = strip_state(b, y, hd);
    let hx = 28 + ww + 10;
    let room = W - 10 - sw - 10 - hx;
    if room > 0 {
        w::field(b, hx, room, y + 4, y + 21, y + 17, w::fit(rest, &BODY, room), const { &w::st(&BODY, SUB, BG, Align::Left) });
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
    let hw = text4_width(holder, &BODY_B);
    w::field(b, 28, hw, y + 4, y + 21, y + 17, holder, const { &w::st(&BODY_B, VIOLET, BG, Align::Left) });
    let sw = strip_state(b, y, hd);
    // the fact, or the beacon's countdown
    let next_here = k.holder != Holder::Beacon && !k.next.is_empty();
    let mut fact = Buf::<24>::new();
    let (fc, ff): (u16, &'static Font4) = if next_here {
        if k.next_timed {
            fact.push(if k.next.as_bytes() == b"soon" { b"Beacon ".as_slice() } else { b"Beacon in " });
        }
        fact.push(k.soon.as_bytes());
        (if k.next_warn { AMBER } else { VIOLET }, &BODY)
    } else {
        if k.countdown {
            fact.push(b"Beacon in ");
        }
        fact.push(k.right.as_bytes());
        (if k.right_warn { AMBER } else if k.countdown { VIOLET } else { TEXT }, &BODY_B)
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
        if text4_width(l, &BODY) > room {
            l = l.strip_prefix(b"Last ").unwrap_or(l);
        }
        w::field(b, hx, room, y + 4, y + 21, y + 17, w::fit(l, &BODY, room), &w::st(&BODY, lc, BG, Align::Left));
    }
}

/// Single + scope in landscape (HOME-3, HomeB): the active slot's header, its frequency large with mode and power
/// at the right, four settings in a row (tone, step, offset, squelch; a broadcast's RDS text in their place), the
/// S-meter with its reading, the scope strip, and the other two slots on one line, a half each. The regions are
/// the portrait page's (1-13), so leaving for it or coming back draws the page whole.
#[inline(always)] // only in the landscape render: nothing of it in a portrait build
fn single(app: &mut App, lcd: &mut canvas::Band, cx: &Cx<impl ChannelStore>) {
    // (the header 25-45 under the RM-08's 23 px bar; the other slots' line clear of its 24 px hint bar, Dec 8, 2026)
    const MAIN: (i32, i32) = (45, 95);
    const CELLS: i32 = 97;
    const MY: i32 = SINGLE_METER.1;
    const STRIP: (i32, i32) = (148, 30);
    const OTHERS: i32 = 195;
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
        canvas::banded(lcd, 0, 22 + w::TOP_DY, W, 20, BG, |lcd| {
            w::badge(lcd, 8, 25 + w::TOP_DY, a, true, BG);
            let r: &[u8] = if !ht.is_empty() { ht.as_bytes() } else if state == "idle" { b"" } else { state.as_bytes() };
            let rw = text4_width(r, &BODY_B) + 10 + if state == "RX muted" { 40 } else { 0 };
            let hw = W - 8 - rw - 8 - 26;
            w::field(lcd, 26, hw, 22 + w::TOP_DY, 40 + w::TOP_DY, 36 + w::TOP_DY, w::fit(h.as_bytes(), &BODY, hw), const { &w::st(&BODY, SUB, BG, Align::Left) });
            if !ht.is_empty() {
                w::field(lcd, 26 + hw, W - 8 - 26 - hw, 22 + w::TOP_DY, 40 + w::TOP_DY, 36 + w::TOP_DY, ht.as_bytes(), &w::st(&BODY, sc, BG, Align::Right));
            } else if matches!(state, "RX" | "TX" | "MON" | "WFM" | "RX muted") {
                let st = if state == "RX muted" { "RX" } else { state };
                let tw = w::tag(lcd, W - 8, 24 + w::TOP_DY, st.as_bytes(), if state == "RX muted" { GREEN } else { sc }, BG);
                if state == "RX muted" {
                    w::field(lcd, 26 + hw, W - 8 - tw - 4 - 26 - hw, 22 + w::TOP_DY, 40 + w::TOP_DY, 36 + w::TOP_DY, b"Muted", const { &w::st(&BODY, AMBER, BG, Align::Right) });
                }
            } else if state != "idle" {
                w::field(lcd, 26 + hw, W - 8 - 26 - hw, 22 + w::TOP_DY, 40 + w::TOP_DY, 36 + w::TOP_DY, state.as_bytes(), &w::st(&BODY, sc, BG, Align::Right));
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
                w::freq(lcd, 8, 8 + mw, 88, fl, &DIG_46, &DIG_28, FREQ, SUB, BG);
            } else {
                let nb = name.as_bytes();
                let font = if text4_width(nb, &NAME_26) <= mw { &NAME_26 } else { &NAME_22 };
                w::field(lcd, 8, mw, 46, 76, 72, w::fit(nb, font, mw), &w::st(font, TEXT, BG, Align::Left));
                w::freq(lcd, 8, 8 + 110, 93, fl, &DIG_17, &DIG_17, SUB, SUB, BG);
                super::home::place_field(lcd, RIGHT_X - 4, 79, 95, 93, pl.as_bytes(), BG);
            }
            if bcast {
                if stereo {
                    w::tag(lcd, W - 8, 49, b"STEREO", SUB, BG);
                }
            } else {
                w::field(lcd, RIGHT_X, W - 8 - RIGHT_X, 47, 67, 63, mode.as_bytes(), const { &w::st(&TITLE, TEXT, BG, Align::Right) });
                w::field(lcd, RIGHT_X, W - 8 - RIGHT_X, 69, 89, 85, pw.as_bytes(), &w::st(&TITLE, pc, BG, Align::Right));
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
                let t = super::land::wrap_prefix(t, &BODY, W - 16, (MY - 6 - CELLS) / BODY_STEP);
                w::wrap(lcd, 8, W - 16, CELLS, MY - 6, CELLS + BODY_ASC, BODY_STEP, t, &BODY, if text.is_empty() { DIM } else { TEXT }, BG);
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
                w::field(lcd, x, CW - 4, CELLS, CELLS + 16, CELLS + 12, l.as_bytes(), const { &w::st(&BODY, SUB, BG, Align::Left) });
                w::field(lcd, x, CW - 4, CELLS + 16, CELLS + 34, CELLS + 30, w::fit(v[i].as_bytes(), &BODY_B, CW - 4), const { &w::st(&BODY_B, TEXT, BG, Align::Left) });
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
            w::field(lcd, mx, W - 16, MY - 6, MY + 12, MY + 8, t.as_bytes(), &w::st(&TITLE, if on { GREEN } else { TEXT }, BG, Align::Left));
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
            w::field(lcd, 216, W - 8 - 216, MY - 6, MY + 12, MY + 8, reading.as_bytes(), const { &w::st(&BODY_B, TEXT, BG, Align::Right) });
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
                    lcd.text4_rows(mx + i as i32 * 200 / 7, STRIP.0 + 12, t.as_bytes(), &BODY, SUB, BG, STRIP.0, STRIP.0 + 16);
                }
                w::field(lcd, 8, W - 16, STRIP.0 + 20, STRIP.0 + 38, STRIP.0 + 34, sig.as_bytes(), const { &w::st(&BODY, SUB, BG, Align::Left) });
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
                let sw = if st == "idle" { 0 } else { text4_width(st.as_bytes(), &BODY) };
                let tw = W / 2 - 28 - sw - 12;
                w::field(lcd, x + 28, tw, OTHERS, OTHERS + 19, OTHERS + 15, w::fit(t.as_bytes(), &BODY, tw), const { &w::st(&BODY, TEXT, BG, Align::Left) });
                if sw > 0 {
                    w::field(lcd, x + W / 2 - 8 - sw, sw, OTHERS, OTHERS + 19, OTHERS + 15, st.as_bytes(), &w::st(&BODY, c, BG, Align::Right));
                }
            });
        }
    }
}

// The mobile face (layouts 0 and 2; the mock-up's m1-m5). A and B are two equal full-width rows; C is not a row:
// on the RM-08 it is the data receiver (APRS, the pager), shown as one strip in the hint bar's rows ([`c_strip`]),
// as home has no hint bar here (the keys are printed on the front panel). Read at arm's length: the frequency in
// 67 px (58, 46 where that doesn't fit) without the 10 Hz digits, mode and power in 16 px bold beside it, under it one
// 18 px line (the channel number or VFO, the name or band, then tone and offset or the state). The state is a pill at
// the row's top right (RX with the reading); a transmitting row turns red. Each row is drawn whole when anything on
// it changed, the pill alone when only it did.

/// The rows: A under the status bar, a 1 px line, B down to the strip.
pub(crate) const M_TOP: i32 = w::SBAR_H;
pub(crate) const M_ROW: i32 = (w::HINT_Y - M_TOP - 1) / 2;
/// The frequency's right edge; the right column's (the pill over mode over power, 16 px bold: the frequency's
/// 67 px digits take the rest of the row, bench feedback Dec 7, 2026).
pub(crate) const M_DIG_R: i32 = 244;
pub(crate) const M_RIGHT: i32 = W - 8;
/// The state pill's box: its left edge, its top below the row's, its height.
pub(crate) const M_PILL: (i32, i32, i32) = (M_DIG_R + 2, 6, 22);
/// Baselines below the row's top: the frequency, mode, power, the second line.
pub(crate) const M_BASE: (i32, i32, i32, i32) = (61, 47, 67, 89);

/// Slot `s`'s row (A or B): its top.
#[inline(always)]
pub(crate) fn m_row(s: u8) -> i32 {
    M_TOP + (s > 0) as i32 * (M_ROW + 1)
}

/// A box over home went: the rows and the strip it covered are drawn again whole.
#[inline(always)]
fn m_uncover(app: &mut App, (y, h): (i32, i32)) -> bool {
    for s in 0..2u8 {
        let ry = m_row(s);
        if ry < y + h && ry + M_ROW + 1 > y {
            let p = s as usize;
            app.drawn.hash[R_FRAME + p] = 0;
            app.drawn.hash[R_INFO + p] = 0;
            app.drawn.hash[R_SUB + p] = 0;
            app.drawn.hash[R_HEAD + p] = 0;
            app.drawn.hash[R_FREQ + p] = 0;
        }
    }
    if y + h > w::HINT_Y {
        app.drawn.hash[R_HINT] = 0;
    }
    true
}

/// "146.520": MHz to the kHz; "146.5125" where the 100 Hz digit is used (6.25 and 8.33 kHz channels).
#[inline(always)]
fn m_freq(f: Freq10) -> Buf<12> {
    let mut t = w::freq3(f);
    let sub = (f & !ferrite_core::freq::NAMED) % 100;
    if sub >= 10 && f & ferrite_core::freq::NAMED == 0 {
        t.push(&[b'0' + (sub / 10) as u8]);
    }
    t
}

/// "T 100.0  +5M": the values that fit in `wd` at `f`, two spaces between (one where two don't fit), the later ones
/// dropped first.
#[inline(always)]
fn m_join(parts: &[&[u8]], f: &'static Font4, wd: i32) -> Buf<40> {
    let mut t = Buf::<40>::new();
    for n in (1..=parts.len()).rev() {
        for gap in [&b"  "[..], b" "] {
            t.clear();
            for p in parts[..n].iter().filter(|p| !p.is_empty()) {
                if !t.is_empty() {
                    t.push(gap);
                }
                t.push(p);
            }
            if text4_width(t.as_bytes(), f) <= wd {
                return t;
            }
        }
    }
    t.clear();
    t
}

/// What a row shows: the key hashes it and the drawing reads it.
struct MRow {
    s: u8,
    sel: bool,
    kind: u8,
    tx: bool,
    /// Receiving (the squelch open and heard): the tab solid green and a green frame round the row (bench feedback
    /// Dec 8, 2026: the pill alone was "way too subtle").
    rx: bool,
    digits: Buf<12>,
    /// A named channel's name, in the frequency's place (its frequency small on the second line); empty: the
    /// digits (bench feedback Dec 8, 2026: "large channel name, VFO is good").
    big: Buf<16>,
    /// The frequency with its 10 Hz digits (a 6.25 kHz or 8.33 kHz frequency, VFO-18.3): drawn as the cards draw it.
    full: Option<Freq10>,
    mode: Buf<16>,
    power: Buf<16>,
    pc: u16,
    lead: Buf<16>,
    text: Buf<32>,
    info: Buf<40>,
    ic: u16,
    /// The state pill: its text (empty: none) and colour.
    pill: Buf<16>,
    pill_c: u16,
}

/// The pill's text: the state with the reading ("RX S7"); for RX the reading alone where both don't fit ("S9+20");
/// else the state, and true: the reading goes on the second line (a dBm reading, SQL-12.3).
#[inline(always)]
fn m_pill(state: &str, sig: &[u8]) -> (Buf<16>, bool) {
    const WD: i32 = M_RIGHT - M_PILL.0 - 10;
    let mut t = Buf::<16>::from(state.as_bytes());
    if sig.is_empty() {
        return (t, false);
    }
    t.push(b" ");
    t.push(sig);
    if text4_width(t.as_bytes(), &UI_16B) > WD && state == "RX" {
        t.set(sig);
    }
    if text4_width(t.as_bytes(), &UI_16B) > WD {
        return (Buf::from(state.as_bytes()), true);
    }
    (t, false)
}

#[inline(always)]
fn m_gather(app: &mut App, cx: &Cx<impl ChannelStore>, s: u8, a: u8) -> MRow {
    let live = cx.live;
    let p = s as usize;
    let lv = live.slots[p];
    let (state, sc) = app.state(s, live);
    let kind = super::home::card_kind(app, s);
    let cfg = *app.slots[p].cfg();
    let tx = state == "TX";
    // the second line's lead: the header's first word (the channel number, VFO, SCAN), then the name, else the
    // header's rest (the band)
    let mut head = Buf::<32>::new();
    app.head_text(s, live, cx.store, &mut head);
    let hb = head.as_bytes();
    let dot = " \u{b7} ".as_bytes();
    let (word, rest) = match hb.windows(dot.len()).position(|x| x == dot) {
        Some(n) => (&hb[..n], &hb[n + dot.len()..]),
        None => (hb, &b""[..]),
    };
    let lead = Buf::<16>::from(&word[..word.len().min(16)]);
    let name = app.card_name(s, live, cx.store);
    let mut text = Buf::<32>::from(if name.is_empty() { rest } else { name.as_bytes() });
    let shown = app.shown_freq(s, live);
    let f = app.label(s, shown);
    let (mut mode, mut tone, mut shift) = (Buf::<16>::new(), Buf::<16>::new(), Buf::<16>::new());
    mode_chip(&cfg, &mut mode);
    card_tone(&cfg, &mut tone);
    if cfg.split {
        shift.set(b"TX ");
        shift.push(slot::mhz3(cfg.offset.max(0) as Freq10).as_bytes());
    } else {
        shift_chip(&cfg, &mut shift);
    }
    let mut power = Buf::<16>::from(super::transmit::power_name(app, s).as_bytes());
    let pc = if tx {
        WHITE
    } else if super::transmit::tx_block(app, s).is_some() {
        AMBER
    } else {
        TEXT
    };
    let mut digits = m_freq(f);
    let fl = f & !ferrite_core::freq::NAMED;
    // (an 8.33 kHz step's frequency by its frequency, 0 7 3 4: always with them, VFO-18.3)
    let mut full = (f & ferrite_core::freq::NAMED == 0 && (!fl.is_multiple_of(10) || cfg.step == crate::slot::STEP_833)).then_some(f);
    // the state: a tag's in the pill (with the reading while the squelch is open), the others on the second line
    let sig = match () {
        _ if !lv.squelch_open || kind != 0 => Buf::new(),
        _ if app.set.smeter_dbm => w::dbm_text(lv.rssi),
        _ => Buf::from(w::s_text(lv.rssi).as_bytes()),
    };
    let (mut pill, mut pill_c) = (Buf::<16>::new(), sc);
    let mut info = Buf::<40>::new();
    let mut ic = if tx { WHITE } else { TEXT };
    let mut wide = Buf::<24>::new();
    let mut spilled = false;
    let values = match state {
        "RX" | "TX" | "MON" | "WFM" => {
            (pill, spilled) = m_pill(state, sig.as_bytes());
            true
        }
        "RX muted" => {
            ((pill, spilled), pill_c) = (m_pill("RX", sig.as_bytes()), GREEN);
            (info, ic) = (Buf::from(b"Muted"), AMBER);
            false
        }
        _ if wide_state(state, &lv, cfg.rx_tone, &mut wide) => {
            (info, ic) = (Buf::from(wide.as_bytes()), sc);
            false
        }
        "idle" | "scanning" => true,
        _ => {
            (info, ic) = (Buf::from(state.as_bytes()), sc);
            false
        }
    };
    // the room the values leave the name: at least the lead and 6 characters of it
    let info_w = W - 10 - 10 - text4_width(lead.as_bytes(), &UI_18B) - 8 - 6 * 11 - 12;
    if values && lv.scanning {
        // a scan's hits in power's place (HOME-4.1), its last hit at the right
        power.clear();
        let _ = ufmt::uwrite!(power, "{} hits", lv.hits);
        let mut last = Buf::<24>::new();
        if lv.hits > 0 && lv.last_hit != shown {
            last.push(b"last ");
            let hn = app.hit_name(s, live, cx.store);
            if hn.is_empty() {
                last.push(w::freq3(lv.last_hit).as_bytes());
            } else {
                last.push(hn.as_bytes());
            }
        }
        info = m_join(&[last.as_bytes()], &UI_18B, info_w);
    } else if values {
        // tone and shift, the clarifier, the channel's distance and direction (HOME-19)
        let mut clr = Buf::<16>::new();
        if app.slots[p].clar != 0 {
            slot::clar_text(app.slots[p].clar, &mut clr);
        }
        let pl = if name.is_empty() { Buf::new() } else { super::home::place(app, s, live, cx.store) };
        info = m_join(&[tone.as_bytes(), shift.as_bytes(), clr.as_bytes(), pl.as_bytes()], &UI_18B, info_w);
    }
    if spilled {
        // the reading the pill had no room for, first on the second line's right
        let was = info;
        info = m_join(&[sig.as_bytes(), was.as_bytes()], &UI_18B, info_w);
    }
    // a broadcast slot: its MHz, the RDS text (or the channel's name) on the second line, ST for the stereo pilot
    if kind == 2 {
        digits = Buf::from(fm_text(app, s).as_bytes());
        full = None;
        mode.set(b"MHz");
        let bc = super::home::bcast_shown(app, live, s);
        power = if bc.0 { Buf::from(b"STEREO") } else { Buf::new() };
        // a channel's name (BCR-26.9), else the RDS text (or where the broadcast plays, BCR-22), else "No RDS";
        // the programme type at the right (BCR-26.8), or the RDS text beside a name
        let rds = &bc.3.as_bytes()[..bc.3.len().min(32)];
        let elsewhere = state.starts_with("WFM on");
        if name.is_empty() {
            text = Buf::from(if rds.is_empty() { b"No RDS".as_slice() } else { rds });
        }
        // the state on the pill where it fits (muted, off), the programme type at the right where one is sent
        if !values && !elsewhere {
            (pill, _) = m_pill(state, b"");
            if text4_width(pill.as_bytes(), &UI_18B) > M_RIGHT - M_PILL.0 - 10 {
                pill.clear();
            }
        }
        let side = if !name.is_empty() {
            rds
        } else if rest == b"Broadcast" || elsewhere {
            b""
        } else {
            rest
        };
        (info, ic) = (m_join(&[side], &UI_18B, info_w), SUB);
    }
    // a named channel (not while it scans): the name big, the frequency where the name was
    let mut big = Buf::<16>::new();
    if kind == 0 && app.slots[p].on_channel() && !name.is_empty() && !lv.scanning {
        big = Buf::from(name.as_bytes());
        text = Buf::from(match full {
            Some(f) => w::freq3(f),
            None => Buf::from(digits.as_bytes()),
        }.as_bytes());
    }
    // an off slot (HOME-15.2): dim, and how to turn it back on
    if kind == 3 {
        (mode, power, pill) = (Buf::from(b"OFF"), Buf::new(), Buf::new());
        (info, ic) = (Buf::from(b"* turns it back on"), SUB);
    }
    MRow { s, sel: s == a, kind, tx, rx: state == "RX" && !tx, digits, big, full, mode, power, pc, lead, text, info, ic, pill, pill_c }
}

/// A row's ground: red while it transmits; the selected row a shade lighter than the screen (SURFACE), with a 6 px
/// bar in its slot's colour down its whole height and its letter solid, so which slot the keys work on reads at a
/// glance from the driver's seat (bench feedback, Dec 7, 2026: the 4 px bar alone was too faint).
#[inline(always)]
fn m_bg(r: &MRow) -> u16 {
    if r.tx {
        RED
    } else if r.sel && r.kind != 3 {
        // night red has no lighter shade: the selected row is solid red, its text black (DISP-18's filled
        // highlight; bench feedback Dec 8, 2026: invert the active one at night)
        if ferrite_ui::theme::get() == ferrite_ui::theme::NIGHT_RED {
            TEXT
        } else {
            SURFACE
        }
    } else {
        BG
    }
}

/// The slot's tab: its width down the row's left edge (bench review Dec 8, 2026: the letter as a tall tab, not on
/// the second line).
const M_BAR: i32 = 24;

/// The tab, the row's whole height: solid in the slot's colour with the letter in the ground's while selected,
/// outlined with the letter in the slot's colour otherwise; white with red while the row transmits, dim when off
/// and not selected.
#[inline(always)]
fn m_tab(b: &mut canvas::Band, y: i32, r: &MRow, bg: u16) {
    let l = [w::LETTERS[r.s as usize % 3]];
    let (x, h) = (0, M_ROW);
    // (centred in the bar as drawn: bench feedback Dec 8, 2026, centring on the part in sight read as off-centre)
    let lx = x + (M_BAR - text4_width(&l, &UI_20B) + 1) / 2;
    let base = y + h / 2 + 8;
    // (an off slot's tab dim, but solid in its colour while selected: the keys work on it)
    let c = if r.tx {
        WHITE
    } else if r.rx {
        GREEN
    } else if r.kind == 3 && !r.sel {
        DIM
    } else {
        w::slot_colour(r.s)
    };
    b.fill(x, y, M_BAR, h, bg);
    if r.sel || r.tx || r.rx {
        b.fill_r(x, y + 2, M_BAR, h - 4, 3, c);
        b.text4_rows(lx, base, &l, &UI_20B, if r.tx { RED } else { bg }, c, y + 2, y + h - 2);
    } else {
        b.frame_r(x, y + 2, M_BAR, h - 4, 3, c);
        b.text4_rows(lx, base, &l, &UI_20B, c, bg, y + 3, y + h - 3);
    }
}

/// The pill's box (the row's background where there is none).
#[inline(always)]
fn m_pill_draw(b: &mut canvas::Band, y: i32, r: &MRow) {
    let bg = m_bg(r);
    let (x0, top, h) = (M_PILL.0, y + M_PILL.1, M_PILL.2);
    b.fill(x0, top, M_RIGHT - x0, h, bg);
    if r.pill.is_empty() {
        return;
    }
    let (c, fg) = if r.tx { (WHITE, RED) } else { (r.pill_c, BG) };
    let pw = (text4_width(r.pill.as_bytes(), &UI_16B) + 10).min(M_RIGHT - x0);
    b.fill_r(M_RIGHT - pw, top, pw, h, 4, c);
    b.text4_rows(M_RIGHT - pw + 5, top + 17, r.pill.as_bytes(), &UI_16B, fg, c, top + 2, top + h - 1);
}

/// A row whole, from y.
#[inline(always)]
fn m_draw(b: &mut canvas::Band, y: i32, r: &MRow) {
    let bg = m_bg(r);
    let off = r.kind == 3;
    let c = w::slot_colour(r.s);
    let lc = if r.tx {
        WHITE
    } else if off {
        DIM
    } else {
        c
    };
    b.fill(0, y, W, M_ROW, bg);
    let _ = (lc, c);
    m_tab(b, y, r, bg);
    m_freq_col(b, y, r);
    m_col(b, y, r);
    m_pill_draw(b, y, r);
    m_line(b, y, r);
    m_frame(b, y, r);
}

/// The frame's right edge: 2 px ending at the panel's sixth column from the right, just inside the bezel.
const RX_R: i32 = W - 5;

/// Receiving: a 2 px green frame round the row, from the tab to just inside the bezel (its top and bottom in the
/// row's first and last two rows, which nothing else draws in; the right edge redrawn after the second line's fill).
#[inline(always)]
fn m_frame(b: &mut canvas::Band, y: i32, r: &MRow) {
    if !r.rx {
        return;
    }
    b.fill(M_BAR - 4, y, RX_R - (M_BAR - 4), 2, GREEN);
    b.fill(M_BAR - 4, y + M_ROW - 2, RX_R - (M_BAR - 4), 2, GREEN);
    b.fill(RX_R - 2, y, 2, M_ROW, GREEN);
}

/// A channel's big name: its baseline below the row's top (its descenders stay in the frequency's box).
const M_NAME_BASE: i32 = 53;

/// The frequency's box and the mode-and-power column: (x, top below the row's, width, height) each.
const M_DIGITS: (i32, i32, i32, i32) = (M_BAR + 2, 8, M_DIG_R + 2 - M_BAR - 2, M_BASE.0 + 3 - 8);
const M_COL: (i32, i32, i32, i32) = (M_PILL.0, M_BASE.1 - 14, M_RIGHT - M_PILL.0, M_BASE.2 + 4 - (M_BASE.1 - 14));

/// The frequency, its box painted whole (the digits' own rows only: their line box would cover the row; 58 px where
/// 67 doesn't fit, 46 where neither does).
#[inline(always)]
fn m_freq_col(b: &mut canvas::Band, y: i32, r: &MRow) {
    let bg = m_bg(r);
    let (fg, sub) = if r.tx {
        (WHITE, WHITE)
    } else if r.kind == 3 {
        (DIM, DIM)
    } else {
        (FREQ, TEXT)
    };
    b.fill(M_DIGITS.0, y + M_DIGITS.1, M_DIGITS.2, M_DIGITS.3, bg);
    // 67 px; 58 where that doesn't fit ("146.520"), 46 below it ("1296.125")
    let room = M_DIG_R - M_DIGITS.0 - 2;
    let f: &'static Font4 = if text4_width(r.digits.as_bytes(), &DIG_67) <= room {
        &DIG_67
    } else if text4_width(r.digits.as_bytes(), &DIG_58) <= room {
        &DIG_58
    } else {
        &DIG_46
    };
    let base = y + M_BASE.0;
    if !r.big.is_empty() {
        // the name, from the tab: 26 px, else 22 (all 16, whole: a channel's name is never cut on home)
        let nb = r.big.as_bytes();
        let room = M_DIGITS.0 + M_DIGITS.2 - (M_DIGITS.0 + 1);
        let f: &'static Font4 = if text4_width(nb, &NAME_26) <= room {
            &NAME_26
        } else {
            &NAME_22
        };
        let nb = w::fit(nb, f, room);
        let base = y + M_NAME_BASE;
        b.text4_rows(M_DIGITS.0 + 1, base, nb, f, fg, bg, y + M_DIGITS.1, y + M_DIGITS.1 + M_DIGITS.3);
    } else if let Some(full) = r.full {
        // its 10 Hz digits small beside it, as the cards have them
        let mut fb = [0u8; 16];
        let n = ferrite_core::freq::format(full, &mut fb);
        let fw = text4_width(&fb[..n - 3], &DIG_46) + 4 + text4_width(&fb[n - 2..n], &DIG_28);
        w::freq(b, M_DIG_R - fw, M_DIG_R, base, full, &DIG_46, &DIG_28, fg, sub, bg);
    } else {
        let fw = text4_width(r.digits.as_bytes(), f);
        b.text4_rows(M_DIG_R - fw, base, r.digits.as_bytes(), f, fg, bg, base - w::digit_h(f) - 2, base + 2);
    }
}

/// Mode over power at the right, the column's box painted whole.
#[inline(always)]
fn m_col(b: &mut canvas::Band, y: i32, r: &MRow) {
    let bg = m_bg(r);
    let sub = if r.tx {
        WHITE
    } else if r.kind == 3 {
        DIM
    } else {
        TEXT
    };
    b.fill(M_COL.0, y + M_COL.1, M_COL.2, M_COL.3, bg);
    for (t, base, col) in [(&r.mode, y + M_BASE.1, sub), (&r.power, y + M_BASE.2, r.pc)] {
        // (16 px bold: the column beside the 67 px digits; a word wider than it, STEREO, fitted)
        let f: &'static Font4 = &UI_16B;
        let t = w::fit(t.as_bytes(), f, M_RIGHT - M_DIG_R - 2);
        let tw = text4_width(t, f);
        b.text4_rows(M_RIGHT - tw, base, t, f, col, bg, base - 14, base + 4);
    }
}

/// The second line's rows: from its top, how many.
const M_LINE: (i32, i32) = (M_BASE.3 - 14, 19);

/// A row's second line, its rows whole (the selection bar's part too): the lead in the slot's colour, the name, the
/// values (or the state) at the right.
#[inline(always)]
fn m_line(b: &mut canvas::Band, y: i32, r: &MRow) {
    let bg = m_bg(r);
    let off = r.kind == 3;
    let (sub, lc) = if r.tx {
        (WHITE, WHITE)
    } else if off {
        (DIM, DIM)
    } else {
        (TEXT, w::slot_colour(r.s))
    };
    let (y0, y1) = (y + M_LINE.0, y + M_LINE.0 + M_LINE.1);
    // (the tab at the left is the row's: left as it is)
    b.fill(M_BAR, y0, W - M_BAR, y1 - y0, bg);
    let base = y + M_BASE.3;
    let mut x = M_BAR + 8 + b.text4_rows(M_BAR + 8, base, r.lead.as_bytes(), &UI_18B, lc, bg, y0, y1) + 8;
    let iw = text4_width(r.info.as_bytes(), &UI_18B);
    let ic = if off { SUB } else { r.ic };
    b.text4_rows(M_RIGHT - iw, base, r.info.as_bytes(), &UI_18B, ic, bg, y0, y1);
    let room = M_RIGHT - iw - 12 - x;
    if room > 0 {
        x += b.text4_rows(x, base, w::fit(r.text.as_bytes(), &UI_18B, room), &UI_18B, sub, bg, y0, y1);
    }
    let _ = x;
    m_frame(b, y, r);
}

/// Watch + activity (HOME-3's layout 2): the slot's last minute under its frequency, a bar per 1.2 s heard, newest
/// at the right, on a dotted baseline.
#[inline(always)]
fn m_act(lcd: &mut canvas::Band, y: i32, s: u8, bits: u32, bg: u16) {
    let n = super::activity::ACT_BUCKETS as i32;
    // 9 px tall, from under the digits to over the second line (bench feedback Dec 8, 2026: more height)
    let (x0, by, bh) = (40, y + M_BASE.0 + 3, 9);
    // on night red's solid selected row, black bars
    let (on, dim) = if bg == TEXT { (BG, BG) } else { (w::slot_colour(s), DIM) };
    canvas::banded(lcd, x0, by, n * 6, bh, bg, |b| {
        for i in 0..n {
            let x = x0 + (n - 1 - i) * 6;
            if bits & 1 << i != 0 {
                b.fill(x, by, 4, bh, on);
            } else {
                b.fill(x, by, 4, bh - 1, bg);
                b.fill(x, by + bh - 1, 2, 1, dim);
                b.fill(x + 2, by + bh - 1, 2, 1, bg);
            }
            b.fill(x + 4, by, 2, bh, bg);
        }
    });
}

/// The rows, each drawn whole when anything on it changed, the pill alone when only it did.
#[inline(always)] // only in the landscape render: nothing of it in a portrait build
fn mobile(app: &mut App, lcd: &mut canvas::Band, cx: &Cx<impl ChannelStore>) {
    let a = app.active.min(SLOTS as u8 - 1);
    let act = app.home_layout() == 2;
    // DISP-29: the selected row first, where the eye goes
    for s in if a == 1 { [1u8, 0] } else { [0, 1] } {
        let p = s as usize;
        // HOME-13: while the knob turns only the selected row follows
        if s != a && app.held(R_FRAME + p) {
            continue;
        }
        let r = m_gather(app, cx, s, a);
        let y = m_row(s);
        // the row's key leaves the pill and the second line out: a new reading redraws the pill alone, a new RDS
        // text or state the second line alone
        let key = Mix::new().h(&(r.s, r.sel, r.kind, r.tx)).h(&act).get() | 1;
        let fkey = Mix::new().h(&(r.kind, r.tx)).h(&(r.digits, r.full, r.big)).h(&(r.mode, r.power, r.pc)).get() | 1;
        let lkey = Mix::new().h(&(r.s, r.sel, r.kind, r.tx)).h(&(r.lead, r.text)).h(&(r.info, r.ic)).get() | 1;
        let pkey = Mix::new().h(&(r.pill, r.pill_c, r.tx)).get() | 1;
        // receiving's tab and frame, their own key (in R_LINE's two, the edit screen's: home clears them with the rest)
        let rkey = Mix::new().h(&r.rx).get() | 1;
        let bits = if act && r.kind != 3 { Some(app.radio.act[p]) } else { None };
        let akey = Mix::new().h(&bits).get() | 1;
        let bg = m_bg(&r);
        if app.dirty(R_FRAME + p, key) {
            canvas::banded(lcd, 0, y, W, if s == 0 { M_ROW + 1 } else { M_ROW }, BG, |b| {
                m_draw(b, y, &r);
                if let Some(bits) = bits {
                    m_act(b, y, s, bits, bg);
                }
                if s == 0 {
                    b.fill(0, y + M_ROW, W, 1, LINE);
                }
            });
            app.drawn.hash[R_INFO + p] = pkey;
            app.drawn.hash[R_LINE + p] = rkey;
            app.drawn.hash[R_SUB + p] = akey;
            app.drawn.hash[R_HEAD + p] = lkey;
            app.drawn.hash[R_FREQ + p] = fkey;
            continue;
        }
        if app.dirty(R_FREQ + p, fkey) {
            // a tuning step: the frequency's box and the column beside it, not the whole row
            canvas::banded(lcd, M_DIGITS.0, y + M_DIGITS.1, M_DIGITS.2, M_DIGITS.3, BG, |b| m_freq_col(b, y, &r));
            canvas::banded(lcd, M_COL.0, y + M_COL.1, M_COL.2, M_COL.3, BG, |b| m_col(b, y, &r));
        }
        if app.dirty(R_HEAD + p, lkey) {
            canvas::banded(lcd, M_BAR, y + M_LINE.0, W - M_BAR, M_LINE.1, BG, |b| m_line(b, y, &r));
        }
        if app.dirty(R_INFO + p, pkey) {
            canvas::banded(lcd, M_PILL.0, y + M_PILL.1, M_RIGHT - M_PILL.0, M_PILL.2, BG, |b| m_pill_draw(b, y, &r));
        }
        if app.dirty(R_LINE + p, rkey) {
            // receiving starts or ends: the tab and the frame's strips again, not the whole row
            canvas::banded(lcd, 0, y, M_BAR, M_ROW, BG, |b| {
                m_tab(b, y, &r, bg);
                m_frame(b, y, &r);
            });
            for (x, fy, w, h) in [
                (M_BAR, y, W - M_BAR, 2),
                (M_BAR, y + M_ROW - 2, W - M_BAR, 2),
                (RX_R - 2, y + 2, 2, M_ROW - 4),
            ] {
                canvas::banded(lcd, x, fy, w, h, BG, |b| {
                    b.fill(x, fy, w, h, bg);
                    m_frame(b, y, &r);
                });
            }
        }
        if let Some(bits) = bits.filter(|_| app.dirty(R_SUB + p, akey)) {
            m_act(lcd, y, s, bits, bg);
        }
    }
}

/// Home's strip is up in the hint bar's place: the mobile face on home (not the single + scope page, the drive view,
/// Low Power Mode's page) with no toast over it.
#[inline(always)]
pub(crate) fn strip_here(app: &App) -> bool {
    matches!(app.screen, crate::Screen::Home)
        && !app.toast_shown()
        && !app.lpm_home()
        && !app.drive_view()
        && matches!(app.home_layout(), 0 | 2)
}

/// C, the data receiver, as one strip in the hint bar's rows (the mock-up's): its letter, then on the APRS slot the
/// newest station heard with its distance and direction and the count at the right ("14 heard"), a message for us
/// on amber ("2 new from VE7ABC"); on a plain slot its frequency or name, its header and its state. Drawn when what
/// it shows changed, and again after a toast over it (its region is the hint bar's).
#[inline(always)] // only in the landscape render: nothing of it in a portrait build
pub(crate) fn c_strip(app: &mut App, lcd: &mut impl ferrite_ui::panel::Panel, cx: &Cx<impl ChannelStore>) {
    const S: u8 = 2;
    let live = cx.live;
    let (state, sc) = app.state(S, live);
    let kind = super::home::card_kind(app, S);
    let active = app.active == S;
    let (mut left, mut lc) = (Buf::<48>::new(), TEXT);
    let mut more = Buf::<48>::new();
    let (mut right, mut rc) = (Buf::<32>::new(), sc);
    let mut msg = false;
    // the strip leads with what C receives, not its letter (bench feedback Dec 8, 2026: C is not its own thing on
    // the RM-08, it is APRS or the pager)
    let mut tag: &'static str = "Data";
    match app.aprs_card_as(cx.store.data(), false).filter(|_| kind == 1) {
        Some(k) => {
            msg = k.unread > 0 && k.holder != Holder::Beacon;
            tag = match k.holder {
                Holder::Mode => "APRS",
                Holder::Kiss => "KISS",
                Holder::Beacon => "Tracker",
                Holder::Pager => "POCSAG",
            };
            if msg {
                if k.holder == Holder::Pager {
                    let _ = ufmt::uwrite!(left, "{} new page{}", k.unread, if k.unread == 1 { "" } else { "s" });
                } else {
                    let _ = ufmt::uwrite!(left, "{} new from {}", k.unread, super::lists::Txt(k.unread_from.as_bytes()));
                }
                lc = BG;
            } else if k.rows_n > 0 && !matches!(k.holder, Holder::Kiss | Holder::Pager | Holder::Beacon) {
                let r = &k.rows[0];
                left.set(r.call.as_bytes());
                more.set(if r.right.is_empty() { r.age.as_bytes() } else { r.right.as_bytes() });
            } else {
                (left, lc) = (Buf::from(k.line.as_bytes()), if k.line_warn { AMBER } else { SUB });
            }
            // the fact at the right: the count, the beacon's countdown; TX while a packet goes out (HOME-18)
            if state == "TX" {
                right.set(b"TX");
            } else {
                if k.countdown {
                    right.push(b"Beacon in ");
                }
                right.push(k.right.as_bytes());
                rc = if k.right_warn { AMBER } else { VIOLET };
            }
        }
        None => {
            let name = app.card_name(S, live, cx.store);
            let f = app.label(S, app.shown_freq(S, live));
            left = if !name.is_empty() {
                Buf::from(name.as_bytes())
            } else if kind == 2 {
                let mut t = Buf::from(fm_text(app, S).as_bytes());
                t.push(b" MHz");
                t
            } else {
                Buf::from(w::freq3(f).as_bytes())
            };
            lc = if kind == 3 { DIM } else { TEXT };
            let lv = live.slots[S as usize];
            if lv.scanning {
                // a scan's hits and last hit (HOME-4.1)
                let _ = ufmt::uwrite!(more, "{} hits", lv.hits);
                if lv.hits > 0 && lv.last_hit != app.shown_freq(S, live) {
                    more.push(" \u{b7} last ".as_bytes());
                    let hn = app.hit_name(S, live, cx.store);
                    more.push(if hn.is_empty() { w::freq3(lv.last_hit) } else { Buf::from(hn.as_bytes()) }.as_bytes());
                }
            } else {
                let mut head = Buf::<32>::new();
                app.head_text(S, live, cx.store, &mut head);
                more.set(head.as_bytes());
            }
            if state != "idle" {
                right.set(if state == "RX muted" { b"Muted".as_slice() } else { state.as_bytes() });
            }
        }
    }
    // the key's low bits: the strip's ground and letter, kept while only its texts change
    let geo = 1 | (msg as u32) << 1 | (active as u32) << 2;
    let key = Mix::new().h(&2u8).h(&(left, lc, more)).h(&(right, rc, msg, active)).h(&tag).get() & !7 | geo;
    let prev = app.drawn.hash[R_HINT];
    if !app.dirty(R_HINT, key) {
        return;
    }
    // the strip as it was drawn last (not a toast or another screen's hints since): its texts' rows only
    let texts_only = prev == app.drawn.card[2] && prev & 7 == geo;
    app.drawn.card[2] = key;
    let y = w::HINT_Y;
    let bg = if msg { AMBER } else { BG };
    // the tag: solid while C is the selected slot, outlined otherwise; on a message's amber, in the ground's colour
    let tw = text4_width(tag.as_bytes(), &UI_16B) + 10;
    let tag_end = 5 + tw + 8;
    let draw = |b: &mut canvas::Band| {
        b.fill(0, y, W, ferrite_ui::panel::H - y, bg);
        if !msg {
            b.fill(0, y, W, 1, LINE);
        }
        let base = y + HINT_BASE;
        let (y0, y1) = (y + 1, ferrite_ui::panel::H);
        let tc = if msg { BG } else { VIOLET };
        // the tag's text centred in its box: 2 rows clear of its top and bottom edges (bench feedback Dec 8, 2026)
        let tbase = y + HINT_BASE + 2;
        if active {
            b.fill_r(5, y + 1, tw, 18, 3, tc);
            b.text4_rows(10, tbase, tag.as_bytes(), &UI_16B, bg, tc, y + 2, y + 18);
        } else {
            b.frame_r(5, y + 1, tw, 18, 3, tc);
            b.text4_rows(10, tbase, tag.as_bytes(), &UI_16B, tc, bg, y + 2, y + 18);
        }
        let mut x = tag_end;
        if msg {
            w::envelope(b, x, y + 7, BG);
            x += 18;
        }
        let rw = text4_width(right.as_bytes(), &UI_16B);
        b.text4_rows(W - 8 - rw, base, right.as_bytes(), &UI_16B, if msg { BG } else { rc }, bg, y0, y1);
        let end = W - 8 - rw - if rw > 0 { 10 } else { 0 };
        let l = w::fit(left.as_bytes(), &UI_16B, end - x);
        x += b.text4_rows(x, base, l, &UI_16B, lc, bg, y0, y1) + 10;
        if end - x > 20 {
            let m = w::fit(more.as_bytes(), &UI_16B, end - x);
            b.text4_rows(x, base, m, &UI_16B, if msg { BG } else { SUB }, bg, y0, y1);
        }
    };
    if texts_only {
        canvas::banded_part(lcd, tag_end, y + 1, W - tag_end, ferrite_ui::panel::H - y - 1, bg, draw);
    } else {
        canvas::banded(lcd, 0, y, W, ferrite_ui::panel::H - y, bg, draw);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The 67 and 58 px home digits are cut to the point and the digits (tools/mkassets.py's DIG_HOME): every text the
    /// frequency's box draws in them, a frequency's (named or not, any 10 Hz value) and a broadcast's MHz, is in it.
    #[test]
    fn home_digits_font_has_every_character_it_draws() {
        let ok = |t: &[u8]| t.iter().all(|&c| DIG_67.has(c as char) && DIG_58.has(c as char));
        let mut f: Freq10 = 0;
        while f < 200_000_000 {
            for g in [f, f | ferrite_core::freq::NAMED, f + 1, f + 9, f + 10, f + 99] {
                assert!(ok(m_freq(g).as_bytes()), "{f}: {:?}", m_freq(g));
            }
            f = f * 3 / 2 + 7;
        }
        for mhz in [0u16, 6400, 8750, 8810, 9995, 10800, 10790, u16::MAX] {
            let mut t = Buf::<8>::new();
            super::super::fm::fm_mhz(mhz, &mut t);
            assert!(ok(t.as_bytes()), "{mhz}: {t:?}");
        }
        assert!(!DIG_67.has(' ') && !DIG_67.has('-') && !DIG_58.has('-'), "cut to the set");
    }
}
