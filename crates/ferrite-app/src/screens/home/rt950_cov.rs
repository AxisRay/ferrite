//! Home's cov tests of the RT-950 Pro's cards (`ui-rt950`): run in this UI's build only (screens::cov's `ui` module, build.rs).


// ---- probes the shared cov tests ask of whichever UI this is (`ui::home::...`) ----

/// Where the held peak's meter sits (cov/home.rs's peak tests): layout 0's on the active card, layout 1's under its
/// settings. Its left and top.
pub(crate) fn meter_at(layout: u8, active: u8) -> (i32, i32) {
    if layout == 0 { (10, crate::screens::home::slot_rect(active, active).0 + 109) } else { (8, 170) }
}
