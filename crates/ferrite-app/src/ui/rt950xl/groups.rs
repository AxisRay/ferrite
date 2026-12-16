//! The menu groups' drawing in Ferrite XL (`ui-rt950xl`): a group's nine numbered rows 22 px apart (as quick
//! settings'), the help note under them on three lines of the 16 px text.

use crate::screens::groups::*;
use crate::chan::ChannelStore;
use crate::screens::Cx;
use crate::App;
use ferrite_ui::panel::Panel;
use ferrite_ui::widgets as w;
use ferrite_ui::widgets::Row;

/// A group's rows, its help and its path.
pub(super) fn draw(this: Group, app: &mut App, lcd: &mut impl Panel, cx: &Cx<impl ChannelStore>) {
    let mut gone = ferrite_ui::text::Buf::<24>::new();
    for i in 0..this.items().len() {
        let (name, v, dot, grey) = this.row(app, cx.dev, cx.store, i as u8);
        if i as u8 == this.row && !grey && !fits(name.as_bytes(), v.as_bytes()) {
            gone.set(v.as_bytes());
        }
        let r = Row { num: Some(i as u8 + 1), name: name.as_bytes(), value: v.as_bytes(), dot, selected: i as u8 == this.row, grey };
        app.menu_row(lcd, i, ROWS_Y + 22 * i as i32, 22, &r);
    }
    let (path, help) = this.help(app);
    let h = w::HINT_Y - 2 - HELP_Y;
    if gone.is_empty() {
        app.help_note(lcd, HELP_Y, h, help, path.as_bytes());
    } else {
        // the picked row's value its row had no room for ("Not installed"), first, as the More menu's
        let mut t = ferrite_ui::text::Buf::<160>::new();
        t.set(gone.as_bytes());
        t.push(" \u{b7} ".as_bytes());
        t.push(help.load().as_bytes());
        app.help_box(lcd, HELP_Y, h, t.as_bytes(), path.as_bytes());
    }
}

/// Whether a menu row shows `value` beside `name` (`widgets::list_row`'s 16 px rule).
fn fits(name: &[u8], value: &[u8]) -> bool {
    use ferrite_ui::fonts::MENU;
    use ferrite_ui::gfx::text4_width;
    value.is_empty() || 25 + text4_width(name, &MENU) + 8 + text4_width(value, &MENU) <= ferrite_ui::panel::W - 8
}

/// The rows' top (under the status bar) and the help box's (under nine rows).
const ROWS_Y: i32 = w::SBAR_H;
const HELP_Y: i32 = ROWS_Y + 9 * 22 + 2;

/// For the tests: whether a greyed row shows its reason as its value while another row is picked (Ferrite XL's 16 px rows have no room beside the name: the help says it when the row is picked).
#[cfg(test)]
pub(crate) const REASON_ON_ROW: bool = false;
