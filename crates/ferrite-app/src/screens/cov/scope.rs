//! The band scope (chapter 21): listening and its hints, the trigger (listen and log), the waterfall, the
//! trigger line, and the labels.

use super::*;
use crate::screens::scope::{self, Scope};
use ferrite_core::msg::{ModeLive, SCOPE_BARS};
use ferrite_ui::text::Buf;

fn open() -> T {
    let mut t = T::ready();
    t.open(Dest::BandScope);
    assert_eq!(t.name(), "Scope");
    t
}

fn sc(t: &T) -> Scope {
    match t.screen() {
        Screen::Scope(s) => s,
        s => panic!("not the scope: {}", s.name()),
    }
}

/// A sweep: noise at 40 with a peak of `peak` on bar `at`, sweep number `sweeps`.
fn sweep(t: &mut T, at: usize, peak: u8, sweeps: u8, open: bool) {
    let n = scope::bars_n(&t.app);
    let mut bars = [0u8; SCOPE_BARS];
    bars[..n].fill(40);
    bars[at] = peak;
    let c = t.app.radio.centre;
    t.live.mode = ModeLive::Scope { centre: c, bars, n: n as u8, sweeps, listen: 0, open };
    t.wait(100);
}

/// SCOPE-3, SCOPE-12: SIDE1 listens at the marker, SIDE2 at the strongest, each with its own hints; the box
/// says Listen and whether a signal is there; SIDE again, BACK, # or the knob go back to sweeping.
#[test]
fn listening() {
    let mut t = open();
    assert_eq!(t.screen().mockup(), Some("Scope.png"));
    sweep(&mut t, 5, 90, 1, false);
    t.tap(Key::Side(1));
    assert_eq!(sc(&t).listen, 1);
    t.reads("hints \"PTT\" \"Talk\" \"SIDE1\" \"Stop\" \"OK\" \"Go\"");
    t.shows("Listen");
    t.shows("Quiet  \u{b7} PTT talks here");
    sweep(&mut t, 5, 90, 2, true);
    t.shows("Signal \u{b7} PTT talks here");
    t.tap(Key::Hash); // centre on the strongest: listening stops
    assert_eq!(sc(&t).listen, 0);
    sweep(&mut t, 5, 90, 3, false);
    t.tap(Key::Side(2));
    assert_eq!(sc(&t).listen, 2);
    t.reads("hints \"PTT\" \"Talk\" \"SIDE2\" \"Stop\" \"OK\" \"Go\"");
    t.knob(1);
    assert_eq!(sc(&t).listen, 0, "the knob moves the centre and sweeps");
    t.tap(Key::Side(1));
    t.tap(Key::Exit);
    assert_eq!(sc(&t).listen, 0, "BACK stops listening first");
    assert_eq!(t.name(), "Scope");
}

/// SCOPE-3: a centre typed while listening stops the listening and sweeps there.
#[test]
fn recentre_while_listening() {
    let mut t = open();
    sweep(&mut t, 5, 90, 1, false);
    t.tap(Key::Side(1));
    t.cmds();
    let cur = sc(&t);
    let s = scope::recentre(&mut t.app, cur, ferrite_core::freq::mhz(146));
    assert!(matches!(s, Screen::Scope(x) if x.listen == 0));
    assert!(t.cmds().iter().any(|c| matches!(c, RadioCmd::ScopeListen { freq: 0, .. })), "listening off");
}

/// SCOPE-10: the trigger set to listen: three sweeps over the line listen to the peak (BACK stops, in the
/// hints); its squelch closing after it was heard sweeps again.
#[test]
fn trigger_listens() {
    let mut t = open();
    t.app.set.scope_trig = 1;
    t.hold(Key::Digit(2)); // the trigger line low
    for k in 1..=3 {
        sweep(&mut t, 7, 120, k, false);
    }
    assert_eq!(sc(&t).listen, 3, "{:?}", sc(&t));
    t.reads("hints \"PTT\" \"Talk\" \"BACK\" \"Stop\" \"OK\" \"Go\"");
    t.shows("60 bars \u{b7} 25k \u{b7} 10.0 ms \u{b7} Mon"); // the trigger named in the info line, all of it shown
    t.hides("Monitor");
    assert!(t.px(50, 162, ferrite_ui::gfx::RED) > 0, "the trigger line and the bar over it red");
    sweep(&mut t, 7, 120, 4, true);
    assert!(sc(&t).heard);
    sweep(&mut t, 7, 120, 5, false);
    assert_eq!(sc(&t).listen, 0, "it went quiet: sweeping again");
}

/// SCOPE-10: the trigger set to log says so in a toast.
#[test]
fn trigger_logs() {
    let mut t = open();
    t.app.set.scope_trig = 2;
    t.hold(Key::Digit(2));
    for k in 1..=3 {
        sweep(&mut t, 7, 120, k, false);
    }
    assert!(t.toast().starts_with("Over the line / "), "{}", t.toast());
    assert_eq!(sc(&t).listen, 0);
}

/// SCOPE-6, SCOPE-6.2: on out of the box; each sweep paints one row (3 px on the RT-950) of the levels' colours in
/// the band under the graph's labels (y 144 to 222 on the RT-950), the row after it dark; after the band's rows (26)
/// it starts at the top. (The short screen's numbers from the same constants.)
#[test]
fn waterfall_rows() {
    use scope::{WF_ROW as RH, WF_ROWS as N, WF_Y};
    use ferrite_ui::panel::W;
    let mut t = open();
    assert!(t.app.set.scope_wf, "on by default (decision 533)");
    let band = |t: &T, c: u16| t.px(WF_Y, WF_Y + N * RH, c);
    sweep(&mut t, 3, 200, 1, false);
    let bw = (W / scope::bars_n(&t.app) as i32).max(1);
    assert_eq!(band(&t, scope::heat(200)), (bw * RH) as usize, "one row's peak: one bar wide, a row high");
    assert!(band(&t, scope::heat(40)) > 0, "the noise's colour");
    // Row k of the band holds sweep k (mod N); the one after the newest is background.
    let row_has = |t: &T, k: i32, c: u16| t.px(WF_Y + RH * k, WF_Y + RH * (k + 1), c);
    assert_eq!(row_has(&t, 1, scope::heat(200)), (bw * RH) as usize, "sweep 1 in row 1");
    for k in 2..=N as u8 + 1 {
        sweep(&mut t, k as usize, 200, k, false);
    }
    assert_eq!(row_has(&t, 1, scope::heat(200)), (bw * RH) as usize, "sweep N + 1 wrapped to row 1");
    assert_eq!(row_has(&t, 2, ferrite_ui::gfx::BG), (W * RH) as usize, "the next row's place dark");
    assert_eq!(row_has(&t, N - 1, scope::heat(200)), (bw * RH) as usize, "sweep N - 1 still in the last row");
    let colours: std::collections::BTreeSet<u16> = (0..=255u8).step_by(8).map(scope::heat).collect();
    assert!(colours.len() >= 5, "dark blue through teal and green to amber: {colours:?}");
}

/// SCOPE-6.1: the waterfall on draws the graph shorter (on the RT-950 72 px high, base at y 122, labels under it);
/// off, the graph is full height (112 px, base 162) with nothing under its labels. Turning it either way with the
/// scope up redraws the area once: no line, bar or row is left where the other layout had it.
#[test]
fn waterfall_layout() {
    use ferrite_ui::gfx::{BG, LINE};
    use ferrite_ui::panel::W;
    use scope::{BASE, BASE_WF, BOX_Y, TOP, WF_ROW, WF_ROWS, WF_Y};
    let mut t = open();
    let base_line = |t: &T, y: i32| t.px(y, y + 1, LINE) == W as usize;
    let tallest = |t: &T| (TOP..BASE + 8).find(|&y| t.px(y, y + 1, ferrite_ui::gfx::AMBER) > 0);
    let band = (WF_Y, WF_Y + WF_ROWS * WF_ROW);
    // the marker's bar at the centre, as strong as the graph goes
    let mid = scope::bars_n(&t.app) / 2;
    sweep(&mut t, mid, 255, 1, false);
    assert!(base_line(&t, BASE_WF) && !base_line(&t, BASE), "on: the base at {BASE_WF}");
    assert_eq!(tallest(&t), Some(TOP), "on: a full bar is the shorter graph's height");
    assert!(t.px(band.0, band.1, scope::heat(40)) > 0, "on: a row in the band");
    for (wf, sweeps) in [(false, 2u8), (true, 3)] {
        t.app.set.scope_wf = wf;
        sweep(&mut t, mid, 255, sweeps, false);
        let base = scope::graph_base(wf);
        let other = scope::graph_base(!wf);
        assert!(base_line(&t, base) && !base_line(&t, other), "{wf}: its base line, not the other's");
        assert_eq!(tallest(&t), Some(TOP), "{wf}: a full bar reaches the graph's top");
        if wf {
            assert!(t.px(band.0, band.1, scope::heat(255)) > 0, "on again: the row at once");
            assert_eq!(t.px(BASE, BASE + 1, LINE), 0, "no line left from the taller graph");
        } else {
            assert_eq!(t.px(BASE + 20, BOX_Y, BG), (W * (BOX_Y - BASE - 20)) as usize, "off: nothing under the labels");
        }
    }
}

/// SCOPE-6.1, SCOPE-10: heights count on the full graph whichever way it is drawn: the same bar is over the
/// same trigger line (red) in both layouts, only drawn shorter with the waterfall on.
#[test]
fn trigger_level_same_either_way() {
    let (full, short) = (scope::BASE - scope::TOP, scope::BASE_WF - scope::TOP);
    assert!(ferrite_ui::widgets::SHORT || (full, short) == (112, 72));
    assert_eq!(scope::drawn_h(full, full), full);
    assert_eq!(scope::drawn_h(full, short), short);
    assert_eq!(scope::drawn_h(1, short), 1, "a bar that shows keeps a pixel");
    assert_eq!(scope::drawn_h(0, short), 0);
    for wf in [false, true] {
        let mut t = open();
        t.app.set.scope_wf = wf;
        t.app.set.scope_line = 5;
        let h = scope::line_h(5);
        // bars 2 px a dB over the floor of 40: one a dB under the line, one on it
        for (k, (peak, red)) in [(40 + (h / 2) as u8 - 1, false), (40 + (h / 2) as u8, true)].into_iter().enumerate() {
            sweep(&mut t, 7, peak, k as u8 + 1, false);
            // the dashed line is one red row; a red bar is many
            let bar_red = (scope::TOP..scope::graph_base(wf)).filter(|&y| t.px(y, y + 1, ferrite_ui::gfx::RED) > 0).count();
            assert_eq!(bar_red > 1, red, "{wf}: peak {peak} against the line at {h}");
        }
    }
}

/// SCOPE-2: the step label, short: hundreds of kHz in M, fractions kept.
#[test]
fn step_labels() {
    let mut b = Buf::<40>::new();
    for (f, want) in [(140_000u32, "1.4M"), (100_000, "1M"), (1_250, "12.5k"), (80_000, "800k"), (125, "1.25k")] {
        b.clear();
        scope::khz(f, &mut b);
        assert_eq!(b.as_bytes(), want.as_bytes(), "{f}");
    }
}
