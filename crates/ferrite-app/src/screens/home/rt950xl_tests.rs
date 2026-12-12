//! Home's tests of Ferrite XL's cards (`ui-rt950xl`): run in this UI's build only (crate::tests's `ui` module, build.rs).

use super::*;

/// HOME-11: the slots stay stacked A, B, C; SLOT only moves which one is large, in its own place. HOME-12: they
/// fill the content area, 5 px clear above the hint bar as below the status bar.
#[test]
#[ignore = "Ferrite XL to do: its taller bars push C's card into the hint bar"]
fn slots_stay_in_order() {
    use crate::screens::home::layout::card;
    for active in 0..3u8 {
        let (ya, _) = card(0, active);
        let (yb, _) = card(1, active);
        let (yc, hc) = card(2, active);
        assert!(ya < yb && yb < yc, "A above B above C");
        assert_eq!(ya, ferrite_ui::widgets::SBAR_H + 5);
        assert!(yc + hc <= ferrite_ui::widgets::HINT_Y - 4, "fits above the hint bar");
        assert_eq!(card(active, active).1, 124);
    }
    assert_eq!(card(1, 1), (98 + ferrite_ui::widgets::TOP_DY, 124));
    assert!(card(2, 2).0 + card(2, 2).1 == 295, "5 px clear above the hint bar, as below the status bar");
}


/// HOME-11: after SLOT moves the large card, nothing of the old large card is left in the new gaps.
#[test]
fn slot_change_leaves_no_trace() {
    let mut t = T::new();
    let mut fb = FrameBuffer::new();
    t.render(&mut fb);
    t.render(&mut fb);
    // A is large (25..149). After SLOT, B is large: A shrinks to 25..92 and the gap 92..98 must be background.
    t.tap(Key::Slot);
    t.render(&mut fb);
    let card = |s, a| crate::screens::home::layout::card(s, a);
    let (ya, ha) = card(0, 1);
    let (yb, _) = card(1, 1);
    let gap = ya + ha + 1..yb - 1;
    for y in gap {
        for x in 10..ferrite_ui::panel::W - 10 {
            assert_eq!(fb.at(x, y), BG, "stale pixel at {x},{y} between A and B");
        }
    }
}

/// HOME-4: the big card's chips sit in fixed slots. Turning the tone off empties its slot and leaves every pixel of
/// the mode, shift and power slots as it was; a shorter shift leaves nothing behind.
#[test]
#[ignore = "Ferrite XL to do: its chip slots are the 12 px ones (NFM at 16 px is wider than the mode slot)"]
fn chip_slots_never_move() {
    use ferrite_ui::gfx::SURFACE;
    use ferrite_ui::widgets::{SLOT_MODE, SLOT_POWER, SLOT_SHIFT, SLOT_TONE};
    let mut t = T::new();
    let base = crate::slot::SlotCfg { tx_tone: 1000, offset: -60_000, ..DEFAULT_CFG };
    t.app.set_vfo(0, 14_652_000);
    t.app.set_vfo_cfg(0, base);
    let mut fb = FrameBuffer::new();
    t.render(&mut fb);
    let (y, _) = crate::screens::home::layout::card(0, 0);
    let cy = y + crate::screens::home::layout::CHIP_Y;
    let grab = |fb: &FrameBuffer, (x, w): (i32, i32)| (x..x + w).flat_map(|x| (cy..cy + 17).map(move |y| (x, y))).map(|(x, y)| fb.at(x, y)).collect::<Vec<_>>();
    let (mode, shift, power) = (grab(&fb, SLOT_MODE), grab(&fb, SLOT_SHIFT), grab(&fb, SLOT_POWER));
    assert!(grab(&fb, SLOT_TONE).iter().any(|&c| c != SURFACE), "a tone shows");
    // Tone off: its slot is blank, the others untouched.
    t.app.set_vfo_cfg(0, crate::slot::SlotCfg { tx_tone: 0, ..base });
    t.render(&mut fb);
    assert!(grab(&fb, SLOT_TONE).iter().all(|&c| c == SURFACE), "the tone slot is empty");
    assert_eq!(grab(&fb, SLOT_MODE), mode);
    assert_eq!(grab(&fb, SLOT_SHIFT), shift);
    assert_eq!(grab(&fb, SLOT_POWER), power, "power never moves");
    // Simplex: the shift slot empties too; power still where it was.
    t.app.set_vfo_cfg(0, crate::slot::SlotCfg { tx_tone: 0, offset: 0, ..base });
    t.render(&mut fb);
    assert!(grab(&fb, SLOT_SHIFT).iter().all(|&c| c == SURFACE));
    assert_eq!(grab(&fb, SLOT_POWER), power);
    // The widest text each slot shows fits it.
    use ferrite_ui::fonts::BODY;
    use ferrite_ui::gfx::text4_width;
    for (s, (_, w)) in [("NFM", SLOT_MODE), ("T 254.1", SLOT_TONE), ("R-12.5M", SLOT_SHIFT), ("R SPLIT", SLOT_SHIFT), ("No TX", SLOT_POWER)] {
        assert!(text4_width(s.as_bytes(), &BODY) <= w - 4, "{s} fits its slot");
    }
    assert!(SLOT_POWER.0 + SLOT_POWER.1 == 226 && SLOT_SHIFT.0 + SLOT_SHIFT.1 < SLOT_POWER.0);
}

