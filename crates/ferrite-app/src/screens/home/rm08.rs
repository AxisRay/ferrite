//! [`Home`]'s drawing on the RM-08 (`ui-rm08`): its landscape rows (`home_land`) and, while moving, the drive view
//! (0 7 3 5, `home_drive`). Low Power Mode's home is the shared one (lowpower.rs). The keys are the same as on
//! every UI (`mod.rs`).

use crate::screens::home::*;
use ferrite_ui::panel::W;

/// Ferrite XL's portrait cards, built here for their geometry alone ([`card`], [`CHIP_Y`], [`TAG_X`]: the shared
/// helpers and the tests ask for them); the landscape screen never draws them, so none of their drawing is linked.
#[allow(dead_code)]
#[path = "rt950xl.rs"]
mod large;
pub(crate) use large::TAG_X;
#[cfg(test)]
pub(crate) use large::{card, CHIP_Y};

/// [`Home`]'s drawing, on the panel or in a band.
pub(super) fn render(app: &mut App, lcd: &mut canvas::Band, cx: &Cx<impl ChannelStore>) {
    // HOME-3.1: the layout changed while home is up (from the terminal or Console: the menu's way goes through a
    // screen change, which clears): the whole area cleared and every region forgotten, as a new page. The cards
    // stayed behind under the strip's one card before. On a fresh screen (regions all forgotten) nothing more.
    // Low Power Mode's home keeps its own page state in R_PAGE (lowpower.rs); leaving it clears once from here.
    let key = Mix::new().h(&app.home_layout()).get() | 1;
    // 0 7 3 5: the drive view coming or going is a new page too
    let key = if app.drive_view() { key ^ 2 } else { key };
    let was = app.drawn.hash[R_PAGE];
    if was != key && app.home_layout() != crate::lpm::HOME_LOW_POWER {
        if was != 0 {
            lcd.fill(0, w::SBAR_H, W, w::HINT_Y - w::SBAR_H, BG);
            app.drawn.hash[R_HINT + 1..R_PAGE].fill(0);
            app.drawn.meter = [None; SLOTS];
        }
        app.drawn.hash[R_PAGE] = key;
    }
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
