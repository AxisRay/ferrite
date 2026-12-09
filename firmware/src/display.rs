//! The ST7789 (uradio) as the drawing layer's panel. Only the UI task has one.

use crate::bus::Lcd;
use ferrite_ui::panel::{Panel, H, W};
use st7789::St7789;

pub struct Screen(pub St7789<Lcd>, #[cfg(feature = "screen-mirror")] pub Mirror);

/// The RM-08's screen mirror (LINK-80): the panel's calls also coded into the USB link's stream while a host watches
/// (`tasks::link`, `at32_usbd::screen`). Nothing is coded while nobody watches; a stream that broke (the host stopped
/// reading) stays off until the next start.
#[cfg(feature = "screen-mirror")]
pub struct Mirror {
    enc: at32_usbd::screen::Enc,
    live: bool,
}

#[cfg(feature = "screen-mirror")]
impl Mirror {
    /// A start: SYNC, then whatever is drawn (the UI draws everything again).
    pub fn restart(&mut self) {
        self.live = crate::tasks::link::MIRROR_ON.load(core::sync::atomic::Ordering::Relaxed);
        if self.live {
            self.live = self.enc.sync(&mut crate::tasks::link::mirror_put);
        }
    }

    #[inline(always)]
    fn on(&mut self) -> bool {
        self.live && crate::tasks::link::MIRROR_ON.load(core::sync::atomic::Ordering::Relaxed)
    }
}

/// The panel's start-up and mode registers in the radio's orientation (`ferrite_core::model`).
pub const MADCTL: [u8; 1] = [ferrite_core::model::MODEL.madctl];
pub const STARTUP: [st7789::Step; 14] = st7789::startup(&MADCTL);
pub const MODES: [st7789::Step; 3] = st7789::modes(&MADCTL);

/// DISP-32: the mode registers again, in the radio's orientation (the RT-950 Pro's are the driver's own).
#[inline(always)]
pub fn modes(p: &mut St7789<Lcd>) {
    if MADCTL[0] == st7789::MADCTL_RT950 {
        p.modes()
    } else {
        p.modes_with(&MODES)
    }
}


impl Screen {
    pub fn new() -> Self {
        Screen(
            St7789::new(Lcd::new(), W as u16, H as u16),
            #[cfg(feature = "screen-mirror")]
            Mirror { enc: at32_usbd::screen::Enc::new(), live: false },
        )
    }
}

impl Panel for Screen {
    fn window(&mut self, x0: i32, y0: i32, x1: i32, y1: i32) {
        // The drawing layer clips before it gets here.
        self.0.window(x0 as u16, y0 as u16, (x1 - x0 + 1) as u16, (y1 - y0 + 1) as u16);
        #[cfg(feature = "screen-mirror")]
        if self.1.on() {
            self.1.live = self.1.enc.window(x0, y0, x1, y1, &mut crate::tasks::link::mirror_put);
        }
    }
    fn push(&mut self, color: u16, count: u32) {
        self.0.repeat(color, count);
        #[cfg(feature = "screen-mirror")]
        if self.1.on() {
            self.1.live = self.1.enc.push(color, count, &mut crate::tasks::link::mirror_put);
        }
    }
    fn push_buf(&mut self, px: &[u16]) {
        self.0.pixels(px);
        #[cfg(feature = "screen-mirror")]
        if self.1.on() {
            self.1.live = self.1.enc.pixels(px, &mut crate::tasks::link::mirror_put);
        }
    }
    /// SCOPE-14: a key or knob step waiting in the input channel.
    fn input_pending(&self) -> bool {
        !crate::chan::INPUT.is_empty()
    }
}
