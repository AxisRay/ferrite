//! Transmit's tests of the RM-08's short screen (`ui-rm08`): run in this UI's build only (crate::tests's `ui` module, build.rs).

use super::*;

/// The short screen: the keyed slot's card on top, the others in slot order in one row under it, above the hint bar.
#[test]
fn transmit_keeps_slot_order() {
    use crate::screens::transmit::layout_transmit::{place_short, SHORT_Y};
    use crate::screens::transmit::HF_SLOT;
    const { assert!(SHORT_Y + 23 <= ferrite_ui::widgets::HINT_Y) };
    for s in [0, 1, 2, HF_SLOT] {
        let n = if s == HF_SLOT { 3 } else { 2 };
        let cells: std::vec::Vec<_> = (0..n).map(|k| place_short(s, k)).collect();
        assert!(cells.windows(2).all(|p| p[0].0 + p[0].1 < p[1].0), "{cells:?}");
        assert!(cells.last().is_some_and(|c| c.0 + c.1 <= ferrite_ui::panel::W - 6), "{cells:?}");
    }
}
