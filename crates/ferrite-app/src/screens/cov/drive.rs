//! 0 7 3 5, the RM-08's drive view (UI-RULES rule 5's exception): home drawn for driving comes up by itself while
//! the GPS says the car moves and goes when it stops; Always and Never; home's keys unchanged; the RT-950 shows the
//! item greyed and never draws it.

use super::*;
use crate::screens::home_drive::{CARD_H, ROW_Y};
use ferrite_ui::gfx::GREEN;
use ferrite_ui::panel::{H, W};

fn speed(t: &mut T, kmh: u16) {
    let mut f = Sample::sample_fix().unwrap();
    f.speed_kmh = kmh;
    t.s.fix.set(Some(f));
}

/// Pixels of `c` in the drive view's card (under the status bar, above the row).
fn card_px(t: &T, c: u16) -> usize {
    t.px(ferrite_ui::widgets::SBAR_H + 2, ROW_Y - 2, c)
}

/// Auto: up after 5 s at speed, drawn as the big card (green all over while the active slot receives) with the
/// other slot as a row; home's keys as ever; gone after a minute stopped. Always and Never. HOME-20.1.
#[test]
fn drive_view_comes_and_goes() {
    let land = W > H;
    let mut t = T::new();
    assert_eq!(t.app.set.drive, crate::drive::AUTO, "Auto by default");
    speed(&mut t, 0);
    t.wait(2000);
    assert!(!t.app.drive_view(), "parked: home's own layout");
    speed(&mut t, 50);
    t.wait(3000);
    assert!(!t.app.drive_view(), "3 s moving: not yet");
    t.wait(2500);
    assert_eq!(t.app.drive_view(), land, "5 s moving: the drive view, on the RM-08 only");
    assert_eq!(t.screen(), Screen::Home, "it is home");
    // the active slot receives: on the RM-08 its whole card is green
    let a = t.app.active as usize;
    t.live.slots[a].squelch_open = true;
    t.live.slots[a].rssi = -73;
    t.wait(300);
    if land {
        assert!(card_px(&t, GREEN) > (W * CARD_H / 2) as usize, "the card green all over: {}", card_px(&t, GREEN));
        t.shows("RX");
    } else {
        assert!(card_px(&t, GREEN) < (W * 40) as usize, "the RT-950's cards as ever");
    }
    t.live.slots[a].squelch_open = false;
    t.wait(300);
    if land {
        assert_eq!(card_px(&t, GREEN), 0, "idle: the card back to the surface");
    }
    // home's keys are home's: A·B·C moves the active slot, the drive view stays
    let was = t.app.active;
    t.tap(Key::Slot);
    assert_ne!(t.app.active, was, "the slot key still changes the active slot");
    assert_eq!(t.screen(), Screen::Home);
    assert_eq!(t.app.drive_view(), land);
    // a stop at the lights keeps it; a minute stopped takes it away
    speed(&mut t, 0);
    t.wait(30_000);
    assert_eq!(t.app.drive_view(), land, "30 s stopped: still up");
    t.wait(31_000);
    assert!(!t.app.drive_view(), "a minute stopped: home's own layout again");
    // Always and Never
    t.app.set.drive = crate::drive::ALWAYS;
    t.wait(100);
    assert_eq!(t.app.drive_view(), land, "Always: parked too");
    t.app.set.drive = crate::drive::NEVER;
    speed(&mut t, 80);
    t.wait(10_000);
    assert!(!t.app.drive_view(), "Never: not even moving");
}

/// The drive view draws its parts: the active slot's name or frequency, the row's, the strip; nothing under the hint
/// bar but the hint bar (the clip check: nothing cut off).
#[test]
fn drive_view_draws_home() {
    let mut t = T::new();
    t.app.set.drive = crate::drive::ALWAYS;
    t.wait(200);
    let texts = t.texts();
    if W > H {
        assert!(t.app.drive_view());
        for s in 0..3u8 {
            let f = ferrite_ui::widgets::freq3(t.app.tuned_freq(s));
            let name = t.app.card_name(s, &t.live, &t.s);
            let shown = if name.is_empty() { String::from_utf8_lossy(f.as_bytes()).into_owned() } else { String::from_utf8_lossy(name.as_bytes()).into_owned() };
            assert!(texts.contains(shown.split('.').next().unwrap()), "slot {s}: {shown:?} not drawn:\n{texts}");
        }
        // the row is the other of A and B, the strip C: the row's letter at the row's place
        assert!(t.px(ROW_Y, ROW_Y + 52, ferrite_ui::widgets::slot_colour(crate::screens::home_drive::row_slot(t.app.active))) > 0);
        // the quick menu over it and gone (HOME-17): the drive view drawn again where the box was
        let before = t.fb.rgb();
        t.hold(Key::Star);
        assert!(t.app.qmenu.is_some(), "hold * on home: the quick menu, as ever");
        t.tap(Key::Exit);
        t.wait(300);
        assert!(t.app.qmenu.is_none());
        assert!(t.fb.rgb() == before, "home as it was before the box");
    } else {
        assert!(!t.app.drive_view(), "never on the RT-950");
    }
}

/// HOME-20.3, rule 2: the RT-950 shows 0 7 3 5 greyed, saying why, and won't change it; the RM-08's steps Auto, Always, Never.
#[test]
fn drive_view_item() {
    let mut t = T::new();
    t.open(Dest::Sub(7, 3));
    t.tap(Key::Up); // the list wraps (rule 3): the last item, past 0 7 3 4's airband display
    t.shows("Drive view");
    t.knob(1);
    if W > H {
        assert_eq!(t.app.set.drive, crate::drive::ALWAYS);
        t.knob(1);
        assert_eq!(t.app.set.drive, crate::drive::NEVER);
        t.knob(1);
        assert_eq!(t.app.set.drive, crate::drive::AUTO, "round and round");
        assert!(crate::screens::groups::greyed(&t.app, &[7, 3, 5]).is_none());
    } else {
        assert_eq!(t.app.set.drive, crate::drive::AUTO, "greyed: unchanged");
        assert_eq!(crate::screens::groups::greyed(&t.app, &[7, 3, 5]), Some("RM-08 only"));
        t.shows("RM-08 only");
    }
}

/// A passenger's way out: front MENU and EXIT held together on home hide the drive view (the hint bar says how) until
/// the car next stops, and bring it back; neither key does its own thing (hold MENU's V/M, hold EXIT's A/B). Parked,
/// or on the RT-950, the two keys are what they always were. HOME-20.2, HOME-21.1, HOME-21.2, HOME-21.3, KEY-27.1.
#[test]
fn menu_and_exit_hide_the_drive_view() {
    let land = W > H;
    let mut t = T::new();
    speed(&mut t, 50);
    t.wait(6000);
    assert_eq!(t.app.drive_view(), land);
    if !land {
        return; // no front keys and no drive view on the RT-950
    }
    assert_eq!(t.app.screen.hints(&t.app).as_slice()[0], ("MENU+EXIT", "Hide"), "the hint bar says how");
    let (slot, ch) = (t.app.active, t.app.slots[t.app.active as usize].on_channel());
    // MENU first, held past its long press would be (V/M) once EXIT joins it, then EXIT
    t.down(Key::FrontMenu, true);
    t.down(Key::FrontExit, true);
    t.wait(1500);
    t.down(Key::FrontExit, false);
    t.down(Key::FrontMenu, false);
    t.wait(100);
    assert!(!t.app.drive_view(), "hidden: home's own layout while moving");
    assert_eq!(t.app.screen.hints(&t.app).as_slice()[0], ("Hold ABC", "Edit"), "home's own hints");
    assert_eq!(t.screen(), Screen::Home, "no menu opened");
    assert_eq!((t.app.active, t.app.slots[t.app.active as usize].on_channel()), (slot, ch), "no A/B, no V/M");
    assert_eq!(t.app.toast.map(|x| x.head), Some(crate::Buf::from(b"Drive view hidden")), "a toast says so");
    // a stop at the lights keeps it hidden; the other order brings it back
    speed(&mut t, 0);
    t.wait(30_000);
    assert!(!t.app.drive_view(), "30 s stopped: still hidden");
    speed(&mut t, 50);
    t.wait(2000);
    t.down(Key::FrontExit, true);
    t.down(Key::FrontMenu, true);
    t.down(Key::FrontMenu, false);
    t.down(Key::FrontExit, false);
    assert!(t.app.drive_view(), "EXIT then MENU: back");
    assert_eq!(t.app.screen.hints(&t.app).as_slice()[0].0, "MENU+EXIT");
    assert_eq!(t.screen(), Screen::Home);
    // hidden again, then a minute stopped ends the hide: the next drive brings it up by itself
    t.down(Key::FrontMenu, true);
    t.down(Key::FrontExit, true);
    t.down(Key::FrontExit, false);
    t.down(Key::FrontMenu, false);
    assert!(!t.app.drive_view());
    speed(&mut t, 0);
    t.wait(61_000);
    speed(&mut t, 50);
    t.wait(6000);
    assert!(t.app.drive_view(), "the next drive: up again");
    // parked under Auto the two keys together change nothing; MENU alone is home's own (OK: Quick)
    speed(&mut t, 0);
    t.wait(61_000);
    t.tap(Key::FrontExit); // the screen went dark meanwhile: a key wakes it first, as ever
    t.down(Key::FrontExit, true);
    t.down(Key::FrontMenu, true);
    t.down(Key::FrontMenu, false);
    t.down(Key::FrontExit, false);
    assert!(!t.app.drive_view() && !t.app.drive.hidden(), "parked: nothing to hide");
    t.tap(Key::FrontMenu);
    assert!(matches!(t.screen(), Screen::Quick(_)), "MENU as ever");
}
