//! The RM-08's drive view (0 7 3 5, UI-RULES rule 5's exception): home drawn for driving, the active slot as one
//! big card, the other as a row, C along the bottom ([`crate::screens::home_drive`]). Only a drawing of home: its
//! keys are home's. Auto brings it up when the GPS has said the car moves (at least [`ON_KMH`] for [`ON_MS`]) and
//! takes it away when it has said it stopped (under [`OFF_KMH`], or no fix, for [`OFF_MS`]). Kept in the App, not
//! saved: it starts off at every power-on. A portrait screen (the RT-950) never has it; its menu item is greyed.

/// Auto's thresholds: on after 5 s at 10 km/h or more; off after 60 s under 3 km/h or without a fix.
pub const ON_KMH: u16 = 10;
pub const ON_MS: u32 = 5_000;
pub const OFF_KMH: u16 = 3;
pub const OFF_MS: u32 = 60_000;

/// 0 7 3 5's choices, as [`crate::settings::DRIVE_VIEWS`]: Auto, Always, Never.
pub const AUTO: u8 = 0;
pub const ALWAYS: u8 = 1;
pub const NEVER: u8 = 2;

/// Auto's state: whether the car moves, whether the speed says otherwise, and since when (app time in 0.1 s,
/// wrapping: 4 bytes in all, for the App's RAM budget).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Drive {
    pub moving: bool,
    other: bool,
    since: u16,
}

impl Drive {
    /// Parked, as at power-on.
    pub const DEFAULT: Drive = Drive { moving: false, other: false, since: 0 };

    /// A tick's speed from the GPS fix (None: no fix) at `now` (app ms).
    pub fn step(&mut self, now: u32, speed_kmh: Option<u16>) {
        let other = if self.moving { speed_kmh.is_none_or(|v| v < OFF_KMH) } else { speed_kmh.is_some_and(|v| v >= ON_KMH) };
        if !other {
            self.other = false;
            return;
        }
        let t = (now / 100) as u16;
        if !self.other {
            (self.other, self.since) = (true, t);
        }
        let wait = if self.moving { OFF_MS } else { ON_MS };
        if t.wrapping_sub(self.since) as u32 >= wait / 100 {
            (self.moving, self.other) = (!self.moving, false);
        }
    }

    /// Whether home is drawn as the drive view with 0 7 3 5 at `setting`.
    pub fn shown(self, setting: u8) -> bool {
        match setting {
            ALWAYS => true,
            NEVER => false,
            _ => self.moving,
        }
    }
}

impl crate::App {
    /// Home is drawn as the drive view now: a landscape screen (a constant: false on the RT-950), not Low Power
    /// Mode's home, and 0 7 3 5 says so (Auto: while moving).
    #[inline(always)]
    pub(crate) fn drive_view(&self) -> bool {
        (const { ferrite_ui::panel::W > ferrite_ui::panel::H }) && self.home_layout() != crate::lpm::HOME_LOW_POWER && self.drive.shown(self.set.drive)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Steps `d` once a second from `t0` for `secs` seconds at `speed`; the time after.
    fn run(d: &mut Drive, t0: u32, secs: u32, speed: Option<u16>) -> u32 {
        for i in 0..=secs {
            d.step(t0 + i * 1000, speed);
        }
        t0 + secs * 1000
    }

    #[test]
    fn auto_comes_up_after_five_seconds_moving() {
        let mut d = Drive::DEFAULT;
        let t = run(&mut d, 1000, 4, Some(ON_KMH));
        assert!(!d.moving, "4 s at 10 km/h: not yet");
        d.step(t + 1000, Some(ON_KMH));
        assert!(d.moving, "5 s at 10 km/h: up");
        assert!(d.shown(AUTO));
    }

    #[test]
    fn a_short_burst_does_not_bring_it_up() {
        let mut d = Drive::DEFAULT;
        let t = run(&mut d, 0, 4, Some(30));
        let t = run(&mut d, t + 1000, 3, Some(9));
        run(&mut d, t + 1000, 4, Some(30));
        assert!(!d.moving, "two 4 s bursts with a slow gap between: still parked");
        assert!(!d.shown(AUTO));
    }

    #[test]
    fn auto_goes_after_a_minute_stopped() {
        let mut d = Drive::DEFAULT;
        let t = run(&mut d, 0, 6, Some(50));
        assert!(d.moving);
        // a stop at the lights (under a minute) keeps it
        let t = run(&mut d, t + 1000, 59, Some(0));
        assert!(d.moving, "59 s stopped: still up");
        let t = run(&mut d, t + 1000, 10, Some(40));
        assert!(d.moving);
        // between 3 and 10 km/h, crawling: neither starts nor stops it
        let t = run(&mut d, t + 1000, 120, Some(5));
        assert!(d.moving, "crawling at 5 km/h: still up");
        let t = run(&mut d, t + 1000, 59, Some(2));
        assert!(d.moving);
        d.step(t + 1000, Some(2));
        assert!(!d.moving, "60 s under 3 km/h: gone");
    }

    #[test]
    fn auto_goes_after_a_minute_without_a_fix() {
        let mut d = Drive::DEFAULT;
        let t = run(&mut d, 0, 6, Some(50));
        assert!(d.moving);
        let t = run(&mut d, t + 1000, 59, None);
        assert!(d.moving, "a tunnel under a minute: still up");
        let t = run(&mut d, t + 1000, 2, Some(50));
        let t = run(&mut d, t + 1000, 60, None);
        assert!(!d.moving, "60 s without a fix: gone");
        run(&mut d, t + 1000, 120, None);
        assert!(!d.moving, "no fix never brings it up");
    }

    #[test]
    fn always_and_never() {
        let mut d = Drive::DEFAULT;
        assert!(d.shown(ALWAYS) && !d.shown(NEVER) && !d.shown(AUTO), "parked");
        run(&mut d, 0, 6, Some(50));
        assert!(d.shown(ALWAYS) && !d.shown(NEVER) && d.shown(AUTO), "moving");
    }
}
