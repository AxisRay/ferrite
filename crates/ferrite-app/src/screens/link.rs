//! Bluetooth and the link (manual chapter 29): link status (D17, MENU 0 9 2 2; LINK-17) and a write session's
//! progress (D21; LINK-9). The Link task opens the progress with [`App::open`] (`Dest::WriteProgress`) and reads
//! BACK from [`App::take_link_answer`]. Access is the cable, or Bluetooth with the radio's PIN while one is set
//! (LINK-7, LINK-30): no approval prompt and no approved-devices list (decision 104).

use super::shared::*;
use super::table::{Ctx, Table, Val};
use super::{Cx, Hints, View};
use crate::chan::ChannelStore;
use crate::hints;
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
    OtaConfirm,
    OtaProgress,
    OtaFlashing,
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
            LinkPage::OtaConfirm => "OTA confirm",
            LinkPage::OtaProgress => "Updating",
            LinkPage::OtaFlashing => "Flashing",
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
            LinkPage::OtaConfirm => b"Update?",
            LinkPage::OtaProgress => b"Updating",
            LinkPage::OtaFlashing => b"Flashing",
        });
    }

    fn modal(self) -> bool {
        matches!(self.page, LinkPage::Progress | LinkPage::OtaConfirm | LinkPage::OtaProgress | LinkPage::OtaFlashing)
    }

    fn key(self, app: &mut App, e: KeyEvent, st: &impl ChannelStore) {
        use Press::*;
        match (self.page, e.key, e.press) {
            (LinkPage::Progress, Key::Exit, Short | Long) => {
                app.link_answer = Some(LinkAnswer::Cancelled);
                app.back();
                app.show_toast(b"Write cancelled", b"", false);
            }
            (LinkPage::Progress, ..) => {}
            // OTA confirmation strictly requires a physical key press (remote_in == false).
            (LinkPage::OtaConfirm, Key::Menu, Short) if !app.remote_in => {
                app.ota_confirm(st);
            }
            (LinkPage::OtaConfirm, Key::Exit, Short | Long) if !app.remote_in => {
                app.ota_reject(ferrite_core::ota::err::USER_CANCELLED, st);
                app.show_toast(b"Update rejected", b"", false);
            }
            (LinkPage::OtaConfirm, ..) => {}
            (LinkPage::OtaProgress, Key::Exit, Long) if !app.remote_in => {
                app.ota_abort(false, st);
                app.show_toast(b"Update cancelled", b"", false);
            }
            (LinkPage::OtaProgress | LinkPage::OtaFlashing, ..) => {}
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
        if down && self.page == LinkPage::Status {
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
            LinkPage::OtaConfirm => {
                let mut sub = Buf::<32>::new();
                let mut has_ver = false;
                crate::ota::with_ota(cx.store.data(), |a| {
                    let ver = a.state.version_bytes();
                    if !ver.is_empty() {
                        sub.set(ver);
                        has_ver = true;
                    }
                });
                if !has_ver {
                    sub.set(b"Bluetooth firmware update");
                }
                app.message(lcd, b"Update firmware?", sub.as_bytes(), b"Press MENU to confirm on this radio. BACK cancels.", TEXT);
            }
            LinkPage::OtaProgress | LinkPage::OtaFlashing => {
                use ferrite_core::ota::{err, state};
                let (pct, done, total, phase, error, parts_only) = crate::ota::with_ota(cx.store.data(), |a| {
                    (
                        a.state.pct(),
                        a.state.done_chunks(),
                        a.state.total_chunks,
                        a.state.state,
                        a.state.err,
                        a.state.parts_only,
                    )
                })
                .unwrap_or((0, 0, 0, state::IDLE, err::NONE, false));
                let flashing = phase == state::FLASHING;
                let verifying = phase == state::VERIFYING;
                let (title, sub, body) = if error != err::NONE {
                    let (sub, body): (&[u8], &[u8]) = match error {
                        err::LOW_BATTERY => (b"Battery below 30 %", b"Charge the radio to continue. Hold BACK to cancel."),
                        err::BAD_SHA256 => (b"Checksum mismatch", b"Hold BACK, then try the update again."),
                        err::BAD_HEADER => (b"Invalid firmware image", b"Hold BACK and check the update file."),
                        err::SPI_ERROR => (b"SPI flash error", b"Hold BACK, then try the update again."),
                        _ => (b"Invalid firmware data", b"Hold BACK, then try the update again."),
                    };
                    let title: &[u8] = if error == err::LOW_BATTERY { b"Update paused" } else { b"Update failed" };
                    (title, sub, body)
                } else if flashing {
                    (
                        b"Flashing".as_slice(),
                        b"Writing MCU flash...".as_slice(),
                        b"Do not turn off the radio. It will restart automatically.".as_slice(),
                    )
                } else if verifying {
                    (
                        b"Updating".as_slice(),
                        b"Applying & verifying...".as_slice(),
                        b"Checking firmware integrity. Do not turn off the radio.".as_slice(),
                    )
                } else if parts_only {
                    (
                        b"Updating".as_slice(),
                        b"Writing SPI resources".as_slice(),
                        b"Radio muted, TX off. Do not turn off. Hold BACK to cancel.".as_slice(),
                    )
                } else {
                    (
                        b"Updating".as_slice(),
                        b"Receiving over Bluetooth".as_slice(),
                        b"Radio muted, TX off. Do not turn off. Hold BACK to cancel.".as_slice(),
                    )
                };
                app.message(lcd, title, sub, body, TEXT);
                if app.dirty(R_NOTE, Mix::new().h(&pct).h(&done).h(&total).h(&phase).h(&error).get()) {
                    let mut t = Buf::<24>::new();
                    if error != err::NONE {
                        t.set(b"");
                    } else if flashing {
                        t.set(b"Flashing (~20 s)...");
                    } else if verifying {
                        t.set(b"100 % - Verifying...");
                    } else if total > 0 {
                        let _ = uwrite!(t, "{} % ({}/{})", pct, done, total);
                    } else {
                        t.set(b"Working...");
                    }
                    let y = (w::HINT_Y - 30).min(210);
                    w::progress(lcd, W / 2 - 90, y, 180, 6, if flashing { 100 } else { pct }, BLUE);
                    w::field(lcd, 10, W - 20, y + 12, y + 30, y + 26, t.as_bytes(), &w::st(&ferrite_ui::fonts::BODY_B, TEXT, BG, Align::Center));
                }
            }
        }
    }

    fn hints(self, _: &App) -> Hints {
        match self.page {
            LinkPage::Progress => hints!("BACK" "Cancel"),
            LinkPage::Status => hints!("BACK" "Back"),
            #[cfg(feature = "bt-audio")]
            LinkPage::BtSearch => hints!("Push" "Connect", "#" "Again", "EXIT" "Back"),
            #[cfg(feature = "bt-audio")]
            LinkPage::BtDevices(_) => hints!("Knob" "Action", "Push" "Do it", "EXIT" "Back"),
            LinkPage::OtaConfirm => hints!("MENU" "Confirm", "BACK" "Cancel"),
            LinkPage::OtaProgress => hints!("Hold BACK" "Cancel"),
            LinkPage::OtaFlashing => Hints::packed(""),
        }
    }
}

/// The RM-08's Bluetooth device pages (MENU 0 3 9 2 and 0 3 9 3), drawn as its menus are: the scrolling list, the
/// help beside it. Nothing here reaches the transmitter: a page asks the Bluetooth task (`App::bt_ask`) and reads
/// what it says ([`crate::z_bluetooth::BtUi`]).
#[cfg(feature = "bt-audio")]
#[path = "../ui/rm08/z_link_bt.rs"]
mod bt;

/// MENU 0 3 9 2's screen: a search starts as it opens.
#[cfg(feature = "bt-audio")]
pub(crate) fn bt_search(app: &mut App) -> crate::Screen {
    crate::Screen::Link(bt::open_search(app))
}
