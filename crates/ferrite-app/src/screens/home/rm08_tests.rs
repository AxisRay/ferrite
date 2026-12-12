//! Home's tests of the RM-08's landscape rows (`ui-rm08`): run in this UI's build only (crate::tests's `ui` module, build.rs).

use super::*;

/// HOME-11: after SLOT moves the large card, nothing of the old large card is left in the new gaps.
#[test]
fn slot_change_leaves_no_trace() {
    let mut t = T::new();
    let mut fb = FrameBuffer::new();
    t.render(&mut fb);
    t.render(&mut fb);
    t.tap(Key::Slot);
    t.render(&mut fb);
    // landscape: the rows keep their places; the line between A's and B's rows is a line, nothing else
    let y = crate::screens::home_land::m_row(1) - 1;
    for x in 10..ferrite_ui::panel::W - 10 {
        assert_eq!(fb.at(x, y), ferrite_ui::gfx::LINE, "stale pixel at {x},{y} between A and B");
    }
}

/// HOME-4 on a landscape screen (the RM-08's mobile face): a row has mode over power at fixed places at its right,
/// and the tone and shift as one text at the second line's right, the shift last. Turning the tone off blanks the
/// tone and leaves the shift, mode and power as they were; simplex blanks the shift too.
#[test]
fn chip_places_never_move() {
    let mut t = T::new();
    let base = crate::slot::SlotCfg { tx_tone: 1000, offset: -60_000, ..DEFAULT_CFG };
    t.app.set_vfo(0, 14_652_000);
    t.app.set_vfo_cfg(0, base);
    let mut fb = FrameBuffer::new();
    t.render(&mut fb);
    let (t, fb) = (&mut t, &mut fb);
    use crate::screens::home_land::{m_row, M_BASE, M_DIG_R, M_RIGHT};
    use ferrite_ui::assets::UI_18B;
    use ferrite_ui::gfx::{text4_width, BG};
    let y = m_row(0);
    let grab = |fb: &FrameBuffer, x: i32, wd: i32, y0: i32, y1: i32| (x..x + wd).flat_map(|x| (y0..y1).map(move |y| (x, y))).map(|(x, y)| fb.at(x, y)).collect::<Vec<_>>();
    let mut shift = ferrite_ui::text::Buf::<16>::new();
    crate::slot::shift_chip(&base, &mut shift);
    let sw = text4_width(shift.as_bytes(), &UI_18B);
    let (iy0, iy1) = (y + M_BASE.3 - 15, y + M_BASE.3 + 4);
    let col = |b: i32| (M_DIG_R + 4, M_RIGHT - M_DIG_R - 4, y + b - 15, y + b + 4);
    let (mx, mw, my0, my1) = col(M_BASE.1);
    let (px, pw, py0, py1) = col(M_BASE.2);
    let mode = grab(fb, mx, mw, my0, my1);
    let power = grab(fb, px, pw, py0, py1);
    let shift_px = grab(fb, M_RIGHT - sw, sw, iy0, iy1);
    let tone_x = M_RIGHT - sw - 2 - 7 * 11;
    let tone_area = |fb: &FrameBuffer| grab(fb, tone_x, 7 * 11, iy0, iy1);
    // the row's ground: the selected row's is lighter than the screen's (the RM-08's selection)
    let ground = fb.at(tone_x - 6, iy0 + 2);
    let _ = BG;
    assert!(tone_area(fb).iter().any(|&c| c != ground), "a tone shows");
    assert!(shift_px.iter().any(|&c| c != ground), "the shift shows");
    t.app.set_vfo_cfg(0, crate::slot::SlotCfg { tx_tone: 0, ..base });
    t.render(fb);
    assert!(tone_area(fb).iter().all(|&c| c == ground), "the tone's place is empty");
    assert_eq!(grab(fb, M_RIGHT - sw, sw, iy0, iy1), shift_px, "the shift stays at the right");
    assert_eq!(grab(fb, mx, mw, my0, my1), mode);
    assert_eq!(grab(fb, px, pw, py0, py1), power, "power never moves");
    t.app.set_vfo_cfg(0, crate::slot::SlotCfg { tx_tone: 0, offset: 0, ..base });
    t.render(fb);
    assert!(grab(fb, M_RIGHT - sw, sw, iy0, iy1).iter().all(|&c| c == ground), "nothing left of the shift");
    assert_eq!(grab(fb, px, pw, py0, py1), power);
    for s in ["NFM", "No TX", "STEREO"] {
        assert!(text4_width(s.as_bytes(), &ferrite_ui::assets::UI_16B) <= M_RIGHT - M_DIG_R - 2, "{s} fits");
    }
}
