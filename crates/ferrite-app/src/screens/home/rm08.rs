//! [`Home`]'s drawing on the RM-08 (`ui-rm08`): its landscape rows (`home_land`) and, while moving, the drive view
//! (0 7 3 5, `home_drive`). Low Power Mode's home is the shared one (lowpower.rs). The keys are the same as on
//! every UI (`mod.rs`).

use crate::screens::home::*;

/// Where slot `s` is drawn when `active` is the active one (y, height): A's or B's row, or C's strip under the hint
/// bar (C is the data receiver here, never a row). (The contract's tests' item.)
#[cfg(test)]
pub(crate) fn slot_rect(s: u8, active: u8) -> (i32, i32) {
    let _ = active;
    use crate::screens::home_land::{m_row, M_ROW};
    if s == 2 { (w::HINT_Y, ferrite_ui::panel::H - w::HINT_Y) } else { (m_row(s), M_ROW) }
}

/// [`Home`]'s drawing, on the panel or in a band.
pub(super) fn render(app: &mut App, lcd: &mut canvas::Band, cx: &Cx<impl ChannelStore>) {
    if app.home_layout() == crate::lpm::HOME_LOW_POWER {
        return crate::screens::lowpower::render(app, lcd, cx); // PWR-24.7
    }
    if app.drive_view() {
        return crate::screens::home_drive::render(app, lcd, cx); // 0 7 3 5: the drive view, while moving
    }
    crate::screens::home_land::render(app, lcd, cx)
}

/// After a popup closes over home: the rows under it drawn again (or the drive view's), as the cards do on the
/// portrait UIs.
pub(crate) fn uncover(app: &mut App, _lcd: &mut impl Panel, (_x, y, _bw, bh): (i32, i32, i32, i32)) -> bool {
    if app.drive_view() {
        return crate::screens::home_drive::uncover(app); // 0 7 3 5's drive view
    }
    crate::screens::home_land::uncover(app, (y, bh))
}
