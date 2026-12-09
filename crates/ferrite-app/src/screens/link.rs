//! Bluetooth and the link (manual chapter 29): link status (D17, MENU 0 9 2 2; LINK-17) and a write session's
//! progress (D21; LINK-9). The Link task opens the progress with [`App::open`] (`Dest::WriteProgress`) and reads
//! BACK from [`App::take_link_answer`]. Access is the cable, or Bluetooth with the radio's PIN while one is set
//! (LINK-7, LINK-30): no approval prompt and no approved-devices list (decision 104).

use super::shared::*;
use super::table::{Ctx, Table, Val};
use super::{Cx, Hints, View};
use crate::chan::ChannelStore;
use crate::keys::{KeyEvent, Press};
use crate::App;
use ferrite_core::keys::Key;
use ferrite_ui::gfx::*;
use ferrite_ui::panel::{Panel, W};
use ferrite_ui::text::Buf;
use ferrite_ui::widgets as w;
use ufmt::uwrite;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LinkPage {
    Status,
    Progress,
    /// The RM-08's Bluetooth search (MENU 0 3 9 2).
    #[cfg(feature = "bt-audio")]
    BtSearch,
    /// The RM-08's saved Bluetooth devices (MENU 0 3 9 3); true: Push forgets the device instead of connecting.
    #[cfg(feature = "bt-audio")]
    BtDevices(bool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Link {
    pub page: LinkPage,
    pub row: u8,
}

/// The user's answer on the progress screen, for the Link task (LINK-9).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkAnswer {
    Cancelled,
}

const ROWS: [(&str, Val<()>); 4] = [
    // The RM-08's module (its Bluetooth task): off, starting, on, audio connected, or not answering.
    #[cfg(feature = "bt-audio")]
    ("Bluetooth", |Ctx { dev: d, .. }, b| {
        if d.bt {
            b.set(b"Audio connected");
            return BLUE;
        }
        b.set(d.bt08.word());
        TEXT
    }),
    #[cfg(not(feature = "bt-audio"))]
    ("Bluetooth", |Ctx { app: a, dev: d, .. }, b| {
        if d.bt {
            b.set(b"Connected");
            BLUE
        } else {
            b.set(if a.set.bt { b"On, waiting".as_slice() } else { b"Off" });
            TEXT
        }
    }),
    ("Cable", |Ctx { dev: d, .. }, b| {
        if !d.link.cable {
            b.set(b"Not connected");
            return SUB;
        }
        b.set(b"Connected"); // always trusted (LINK-7)
        BLUE
    }),
    ("Writes", |Ctx { dev: d, .. }, b| {
        match d.link.write_pct {
            Some(p) => {
                let _ = uwrite!(b, "Writing, {} %", p);
            }
            None => b.set(b"Idle"),
        }
        TEXT
    }),
    // LINK-30: Bluetooth asks for the radio's PIN while the PIN lock is on.
    ("BT access", |Ctx { app: a, .. }, b| {
        b.set(if a.pin_required() { b"PIN".as_slice() } else { b"Open" });
        TEXT
    }),
];

pub(crate) const STATUS: Table<()> = Table { rows: &ROWS, go: &[], y: 22 + w::TOP_DY as i16, h: 20, style: w::KV_STATUS };

impl Link {
    pub fn new(page: LinkPage) -> Self {
        Link { page, row: 0 }
    }
}

impl View for Link {
    fn name(self) -> &'static str {
        match self.page {
            LinkPage::Status => "Link status",
            LinkPage::Progress => "Writing",
            #[cfg(feature = "bt-audio")]
            LinkPage::BtSearch => "Search devices",
            #[cfg(feature = "bt-audio")]
            LinkPage::BtDevices(_) => "Devices",
        }
    }

    fn title(self, _: &App, b: &mut Buf<10>) {
        b.set(match self.page {
            LinkPage::Status => b"Link".as_slice(),
            LinkPage::Progress => b"Writing",
            #[cfg(feature = "bt-audio")]
            LinkPage::BtSearch => b"Search",
            #[cfg(feature = "bt-audio")]
            LinkPage::BtDevices(_) => b"Devices",
        });
    }

    fn modal(self) -> bool {
        self.page == LinkPage::Progress // LINK-9: keys ignored but BACK
    }

    fn key(self, app: &mut App, e: KeyEvent, _: &impl ChannelStore) {
        use Press::*;
        match (self.page, e.key, e.press) {
            (LinkPage::Progress, Key::Exit, Short | Long) => {
                app.link_answer = Some(LinkAnswer::Cancelled);
                app.back();
                app.show_toast(b"Write cancelled", b"", false);
            }
            (LinkPage::Progress, ..) => {}
            (_, Key::Exit, Short) => app.back(),
            #[cfg(feature = "bt-audio")]
            (LinkPage::BtSearch | LinkPage::BtDevices(_), ..) => bt::key(self, app, e),
            _ => {}
        }
    }

    #[cfg(feature = "bt-audio")]
    fn knob(self, app: &mut App, d: i32, _: &impl ChannelStore) {
        bt::knob(self, app, d);
    }

    fn ptt(self, app: &mut App, down: bool) {
        if down && self.page != LinkPage::Progress {
            super::nav::transmit(app);
        }
    }

    fn render(self, app: &mut App, lcd: &mut impl Panel, cx: &Cx<impl ChannelStore>) {
        let dev = cx.dev;
        match self.page {
            LinkPage::Status => {
                app.table(lcd, &STATUS, cx.live, dev, &(), None);
                app.help_txt(lcd, 160, 48, txt!("Ferrite Console connects by cable or Bluetooth."), b"");
            }
            LinkPage::Progress => {
                let pct = dev.link.write_pct.unwrap_or(100);
                app.message(lcd, b"Writing", b"from Ferrite Console", by_radio!(b"Keys are ignored while Console writes. BACK cancels.", rm08 = b"Keys are ignored while Console writes. EXIT cancels."), TEXT);
                if app.dirty(R_NOTE, Mix::new().h(&pct).get()) {
                    let mut t = Buf::<8>::new();
                    let _ = uwrite!(t, "{} %", pct);
                    let y = (w::HINT_Y - 30).min(210); // a short screen: up, so the percentage clears the hint bar
                    w::progress(lcd, W / 2 - 90, y, 180, 6, pct, BLUE);
                    w::field(lcd, 10, W - 20, y + 12, y + 30, y + 26, t.as_bytes(), &w::st(&ferrite_ui::fonts::BODY_B, TEXT, BG, Align::Center));
                }
            }
            #[cfg(feature = "bt-audio")]
            LinkPage::BtSearch | LinkPage::BtDevices(_) => bt::render(self, app, lcd),
        }
    }

    fn hints(self, _: &App) -> Hints {
        match self.page {
            LinkPage::Progress => Hints::new(&[("BACK", "Cancel")]),
            LinkPage::Status => Hints::new(&[("BACK", "Back")]),
            #[cfg(feature = "bt-audio")]
            LinkPage::BtSearch => Hints::new(&[("Push", "Connect"), ("#", "Again"), ("EXIT", "Back")]),
            #[cfg(feature = "bt-audio")]
            LinkPage::BtDevices(_) => Hints::new(&[("Knob", "Action"), ("Push", "Do it"), ("EXIT", "Back")]),
        }
    }
}

/// The RM-08's Bluetooth device pages (MENU 0 3 9 2 and 0 3 9 3), drawn as its menus are: the scrolling list, the
/// help beside it. Nothing here reaches the transmitter: a page asks the Bluetooth task (`App::bt_ask`) and reads
/// what it says ([`crate::z_bluetooth::BtUi`]).
#[cfg(feature = "bt-audio")]
mod bt {
    use super::*;
    use crate::screens::land::{nm, val, M_ROWS};
    use crate::z_bluetooth::{colons, forget, saved};
    use ferrite_core::rm08bt::Req;

    /// MENU 0 3 9 2: a search starts as the page opens.
    pub(crate) fn open_search(app: &mut App) -> Link {
        app.bt_ask(Req::Search, b"Searching");
        Link::new(LinkPage::BtSearch)
    }

    fn rows(app: &App, page: LinkPage) -> usize {
        match page {
            LinkPage::BtSearch => app.bt.found().len(),
            _ => saved(app.settings()).1,
        }
    }

    fn set_row(l: Link, app: &mut App, row: u8) {
        app.screen = crate::Screen::Link(Link { row, ..l });
    }

    pub(crate) fn key(l: Link, app: &mut App, e: KeyEvent) {
        use Press::*;
        let n = rows(app, l.page) as u8;
        match (l.page, e.key, e.press) {
            (_, Key::Up, Short | Repeat) if n > 0 => set_row(l, app, (l.row + n - 1) % n),
            (_, Key::Down, Short | Repeat) if n > 0 => set_row(l, app, (l.row + 1) % n),
            (LinkPage::BtSearch, Key::Hash, Short) => app.bt_ask(Req::Search, b"Searching"),
            (LinkPage::BtSearch, Key::Menu, Short) if l.row < n => app.bt_ask(Req::Connect(l.row), b"Connecting"),
            (LinkPage::BtDevices(true), Key::Menu, Short) if l.row < n => {
                forget(app.settings_mut(), l.row as usize);
                set_row(Link { page: LinkPage::BtDevices(false), ..l }, app, l.row.min(n.saturating_sub(2)));
                app.show_toast(b"Bluetooth", b"Forgotten", false);
            }
            (LinkPage::BtDevices(false), Key::Menu, Short) if l.row < n => {
                let a = saved(app.settings()).0[l.row as usize];
                app.bt_ask(Req::ConnectAddr(a), b"Connecting");
            }
            _ => {}
        }
    }

    /// The knob: on the search page it moves; on the saved devices it picks Connect or Forget.
    pub(crate) fn knob(l: Link, app: &mut App, d: i32) {
        let n = rows(app, l.page) as i32;
        match l.page {
            LinkPage::BtDevices(f) if n > 0 => {
                if d % 2 != 0 {
                    app.screen = crate::Screen::Link(Link { page: LinkPage::BtDevices(!f), ..l });
                }
            }
            LinkPage::BtSearch if n > 0 => set_row(l, app, (l.row as i32 + d).rem_euclid(n) as u8),
            _ => {}
        }
    }

    pub(crate) fn render(l: Link, app: &mut App, lcd: &mut impl Panel) {
        let n = rows(app, l.page);
        let bt = app.bt;
        let (saved, _) = saved(app.settings());
        app.new_page(lcd, Mix::new().h(&matches!(l.page, LinkPage::BtSearch)).get());
        let gone = app.menu_list(lcd, w::SBAR_H, M_ROWS, n, l.row as usize, |_, i| {
            let mut v = Buf::<24>::new();
            let name = match l.page {
                LinkPage::BtSearch => {
                    let d = &bt.found()[i];
                    if bt.st.peer == Some(d.addr) {
                        v.set(b"Connected");
                    } else {
                        colons(&d.addr, &mut v);
                    }
                    nm(if d.name_n > 0 { d.name() } else { b"(no name)" })
                }
                LinkPage::BtDevices(forget) => {
                    let a = &saved[i];
                    let mut b = Buf::<24>::new();
                    colons(a, &mut b);
                    let shown = bt.name_of(a).map_or(nm(b.as_bytes()), nm);
                    if i == l.row as usize {
                        v.set(if forget { b"Forget" } else { b"Connect" });
                    } else if bt.st.peer == Some(*a) {
                        v.set(b"Connected");
                    }
                    shown
                }
                _ => nm(b""),
            };
            (Some(i as u8 + 1), name, val(v.as_bytes()), false, false)
        });
        let st = &bt.st;
        let note: &[u8] = match (l.page, st.phase) {
            (_, ferrite_core::rm08bt::Phase::Off) => b"Bluetooth off",
            (_, ferrite_core::rm08bt::Phase::Ready) => match l.page {
                LinkPage::BtSearch if st.searching => b"Searching",
                LinkPage::BtSearch if n == 0 => b"None found",
                LinkPage::BtSearch => b"Push: connect",
                _ if n == 0 => b"None yet",
                _ => b"Knob: action",
            },
            _ => b"Not answering",
        };
        let path: &[u8] = if matches!(l.page, LinkPage::BtSearch) { b"MENU 0 3 9 2" } else { b"MENU 0 3 9 3" };
        app.menu_help_text(lcd, w::SBAR_H, note, path, gone.as_bytes());
    }
}

/// MENU 0 3 9 2's screen: a search starts as it opens.
#[cfg(feature = "bt-audio")]
pub(crate) fn bt_search(app: &mut App) -> crate::Screen {
    crate::Screen::Link(bt::open_search(app))
}
