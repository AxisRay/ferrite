//! RM-08 board: every pin the firmware uses, the safe state and start-up. Source: stock V0.14's GPIO init
//! (0x08016EE8) and every use of its pins, `~/Code/rm08/analysis/pinmap.md`. (L) = role is likely, not yet
//! confirmed on a radio; nothing here has run on one yet.
//!
//! The same names as the RT-950's board (`rt950.rs`), so the HAL, `bus.rs` and the tasks don't know which radio they
//! run on. Differences that matter for safety:
//! - **PE6 is the RM-08's transmit enable** (an output, high for a whole transmission), where the RT-950 reads a
//!   PTT on it. The safe state drives it low with the RF paths.
//! - PE2 and PE3 are PTT A and B the other way round from the RT-950 (stock's code; to check on the jack).
//! - The power hold is PC15 (PA11 is USB D- on the RM-08); there is no keypad matrix, no band relay, no keypad light.
//! - PB2 is a third receive path (stock's band 2), PE4 / PE9 switch local and Bluetooth audio.
use crate::hal::gpio::{pin, Mode, Pin, GPIOA, GPIOB, GPIOC, GPIOD, GPIOE};
use crate::hal::{clock, gpio, sys, time, tone};

// RF: active-high path selects, plus the PA drive (DAC2 output, held at 0 V as a GPIO) and the transmit enable.
// Stock's rf_path (0x0801E0A4): band 0 PB0 / PB1, 1 and 3 PE12 / PE7, 2 PB2 / PB1, 4 (HF / CB) PE13 / PE14.
pub static RF_PINS: [Pin; 9] = [
    pin(GPIOB, 0),  // VHF RX
    pin(GPIOB, 1),  // VHF TX
    pin(GPIOE, 12), // UHF RX
    pin(GPIOE, 7),  // UHF TX
    pin(GPIOE, 13), // HF / CB RX
    pin(GPIOE, 14), // HF / CB TX
    pin(GPIOA, 5),  // PA drive (L)
    pin(GPIOB, 2),  // the third receive path (stock's band 2)
    TX_EN,
];
/// PE6: high from the start of a transmission to its end (stock 0x0802595E / 0x08025B44). Low in the safe state.
pub const TX_EN: Pin = pin(GPIOE, 6); // (L)
pub static BK_CS: [Pin; 2] = [pin(GPIOE, 8), pin(GPIOE, 15)]; // BK4829 #0, #1
pub const BK_SCK: Pin = pin(GPIOE, 10);
pub const BK_SDA: Pin = pin(GPIOE, 11);

// Audio
/// PB8 the amplifier (high = on); PE4 the local audio path (high in receive, low in transmit and with Bluetooth
/// audio). Both (L).
pub static AMP_EN: [Pin; 2] = [pin(GPIOB, 8), pin(GPIOE, 4)];
/// PE1: speaker mute, high = muted (L). Muted in the safe state.
pub const SPK_MUTE: Pin = pin(GPIOE, 1);
/// PE9: Bluetooth audio path, high while Bluetooth audio is connected (L).
pub const BT_AUDIO: Pin = pin(GPIOE, 9);

// Power
/// PC15: the power hold latch, set at start-up, cleared to switch off (stock 0x0800CA20, 0x08010E4A).
pub const POWER_HOLD: Pin = pin(GPIOC, 15);
/// PE0: the power/volume knob's switch, low = on.
pub const POWER_SW: Pin = pin(GPIOE, 0);

// SPI flash on SPI2 (PB13 SCK, PB14 MISO, PB15 MOSI). Writes only inside ferrite_core::layout::WRITABLE.
pub const FLASH_CS: Pin = pin(GPIOB, 12);

// Broadcast receiver SI4732 (the same chip and patch as the RT-950's): bit-banged I2C, 7-bit address 0x11
pub const SI_SCL: Pin = pin(GPIOB, 6);
pub const SI_SDA: Pin = pin(GPIOB, 7);
pub const SI4732_ADDR: u8 = 0x11;
pub const SI_RST: Pin = pin(GPIOA, 6);
/// PA7: the broadcast receiver's input (the HF ANT jack or the other input, stock's setting byte +0x43). The RM-08
/// has no second select line (PC5 has no use in stock); both entries are PA7 so the shared code drives one pin.
pub const SI_IN: [Pin; 2] = [pin(GPIOA, 7), pin(GPIOA, 7)];

// GPS on USART3 (PB10 TX, PB11 RX); Bluetooth module on USART1 (PA9 TX, PA10 RX)
pub const GPS_PWR_N: Pin = pin(GPIOA, 8); // low = GPS powered
pub const BT_PWR: Pin = pin(GPIOB, 9); // (L) high = module powered
/// PA3: the Bluetooth module's control line, high while Bluetooth is on (L).
pub const BT_CTL: Pin = pin(GPIOA, 3);

// Display: ST7789-family, 8080 8-bit, data on PD8-PD15, as the RT-950's; landscape (MADCTL 0x60, `MODEL`).
pub const LCD_WR: Pin = pin(GPIOD, 0);
pub const LCD_CS: Pin = pin(GPIOD, 1);
pub const LCD_RST: Pin = pin(GPIOD, 2);
pub const LCD_DC: Pin = pin(GPIOD, 3);
pub const LCD_DATA_PORT: u32 = GPIOD;

// Indicators
pub const LED_RED: Pin = pin(GPIOC, 13); // (L) TX / band B
pub const LED_GREEN: Pin = pin(GPIOC, 14); // (L) RX / band A
pub const SCREEN_LIGHT: Pin = pin(GPIOC, 6); // the only backlight pin
pub const BACKLIGHT: [Pin; 1] = [SCREEN_LIGHT];
pub const LED_ACTIVE_HIGH: bool = true; // (L)

// Keys: five front keys straight to ground (pull-ups), stock's raw codes 0-5; the mic on UART4 (`ferrite_core::mic`)
pub const KEY_DASH: Pin = pin(GPIOC, 0); // raw 0, "—"
pub const KEY_EXIT: Pin = pin(GPIOC, 1); // raw 5
pub const KEY_MENU: Pin = pin(GPIOC, 2); // raw 4
pub const KEY_BAND: Pin = pin(GPIOC, 3); // raw 1
pub const KEY_PUSH: Pin = pin(GPIOC, 4); // raw 3, the channel knob's push
/// The front keys in the order the input task reads them, with what each is.
pub static FRONT_KEYS: [(Pin, ferrite_core::keys::Key); 5] = [
    (KEY_DASH, ferrite_core::keys::Key::Dash),
    (KEY_EXIT, ferrite_core::keys::Key::FrontExit),
    (KEY_MENU, ferrite_core::keys::Key::FrontMenu),
    (KEY_BAND, ferrite_core::keys::Key::Band),
    (KEY_PUSH, ferrite_core::keys::Key::Push),
];
pub const KEY_PTT_A: Pin = pin(GPIOE, 2); // (L) jack pin 1
pub const KEY_PTT_B: Pin = pin(GPIOE, 3); // (L) jack pin 3
pub const ENC_A: Pin = pin(GPIOB, 4);
pub const ENC_B: Pin = pin(GPIOB, 5);
/// UART4 on the mic jack's pin 6: PC10 TX and PC11 RX joined outside, half duplex, 9600.
pub const MIC_TX: Pin = pin(GPIOC, 10);
pub const MIC_RX: Pin = pin(GPIOC, 11);

/// Outputs stock leaves low that sit by RF or audio: APRS TX audio PC12, Bluetooth audio PC9 and PE9, the Bluetooth
/// control line PA3, the broadcast input PA7, PC5 and PE5 (no use found), PD4-PD7 (unused, stock drives them low).
static SAFE_LOW: [Pin; 11] = [
    pin(GPIOC, 12),
    pin(GPIOC, 9),
    BT_AUDIO,
    BT_CTL,
    SI_IN[0],
    pin(GPIOC, 5),
    pin(GPIOE, 5),
    pin(GPIOD, 4),
    pin(GPIOD, 5),
    pin(GPIOD, 6),
    pin(GPIOD, 7),
];

/// First code after reset and in every fault path: every RF path and the transmit enable off, PA drive at 0 V,
/// amps off and the speaker muted, chips deselected, power held. Touches no RAM.
pub fn safe_state() {
    gpio::clocks_on();
    // PA drive: hold the DAC in reset so its output cannot override the GPIO below.
    tone::dac_reset();
    for p in RF_PINS {
        p.output(false, Mode::OutPp);
    }
    for p in AMP_EN {
        p.output(false, Mode::OutPp);
    }
    SPK_MUTE.output(true, Mode::OutPp);
    for p in BK_CS {
        p.output(true, Mode::OutPp);
    }
    BK_SCK.output(false, Mode::OutPp);
    FLASH_CS.output(true, Mode::OutPp);
    for p in SAFE_LOW {
        p.output(false, Mode::OutPp);
    }
    POWER_HOLD.output(true, Mode::OutPp);
    // The mic's wire idles high, as stock's UART4 idle; never driven low here.
    MIC_TX.config(Mode::InPu);
}

/// Called from `__pre_init`, before RAM is initialised (interrupts already masked): the safe state, then
/// the bootloader's SysTick and interrupts off.
pub fn before_ram() {
    safe_state();
    sys::quiesce();
}

/// Everything else the image needs, before any task runs.
pub fn init() {
    clock::init();
    time::init();
    gpio::jtag_off();
    // PA15: stock sets it high once at start and never again (role unknown); as stock.
    pin(GPIOA, 15).output(true, Mode::OutPp);
    LED_RED.output(!LED_ACTIVE_HIGH, Mode::OutPp);
    LED_GREEN.output(!LED_ACTIVE_HIGH, Mode::OutPp);
    SCREEN_LIGHT.output(false, Mode::OutPp);
    POWER_SW.config(Mode::InPu);
    for (p, _) in FRONT_KEYS {
        p.config(Mode::InPu);
    }
    KEY_PTT_A.config(Mode::InPu);
    KEY_PTT_B.config(Mode::InPu);
    ENC_A.config(Mode::InPu);
    ENC_B.config(Mode::InPu);
    MIC_RX.config(Mode::InPu);
    SI_RST.output(false, Mode::OutPp); // SI4732 held in reset until its driver needs it
    // GPS and Bluetooth modules start powered down.
    GPS_PWR_N.output(true, Mode::OutPp);
    BT_PWR.output(false, Mode::OutPp);
    pin(GPIOB, 10).config(Mode::InFloat);
    pin(GPIOA, 9).config(Mode::InFloat);
    // PWR-23: no input left floating: PA4 (DAC1 audio) analog until its first use; PC7 and PC8 (lines from the
    // Bluetooth module) pulled up as stock does.
    pin(GPIOA, 4).config(Mode::Analog);
    pin(GPIOC, 7).config(Mode::InPu);
    pin(GPIOC, 8).config(Mode::InPu);
    BK_SDA.config(Mode::InPu);
    SI_SCL.config(Mode::InPu);
    SI_SDA.config(Mode::InPu);
}

/// Any fault, stray interrupt or panic: interrupts off first so nothing else runs, then the safe state,
/// red LED on, and a restart (SAFE-8.1), or a stop after too many in a row.
pub fn fault() -> ! {
    fault_at(None)
}

/// [`fault`], with the faulting address when known.
pub fn fault_at(pc: Option<u32>) -> ! {
    cortex_m::interrupt::disable();
    safe_state();
    LED_RED.output(LED_ACTIVE_HIGH, Mode::OutPp);
    let again = crate::restart::fault(pc);
    crate::bringup::fault(pc, again);
    if again {
        sys::reboot();
    }
    stop()
}

/// SAFE-8.1: one restart too many in a row, found at start-up: the safe state, the red LED, stopped.
pub fn stopped() -> ! {
    cortex_m::interrupt::disable();
    safe_state();
    LED_RED.output(LED_ACTIVE_HIGH, Mode::OutPp);
    crate::bringup::fault(None, false);
    stop()
}

/// Stopped until the power switch goes off, as the RT-950's (`rt950.rs`): the switch off releases the power hold.
fn stop() -> ! {
    POWER_SW.config(Mode::InPu);
    let mut off = 0u32;
    loop {
        crate::hal::wdt::feed();
        cortex_m::asm::delay(STOP_READ_CYCLES);
        off = if POWER_SW.read() { off + 1 } else { 0 };
        if off >= STOP_OFF_READS {
            POWER_HOLD.output(false, Mode::OutPp);
            for _ in 0..STOP_RELEASE_READS {
                crate::hal::wdt::feed();
                cortex_m::asm::delay(STOP_READ_CYCLES);
            }
            crate::restart::settled();
            sys::reboot();
        }
    }
}

const STOP_READ_CYCLES: u32 = 10_000;
const STOP_OFF_READS: u32 = 600;
const STOP_RELEASE_READS: u32 = 6_000;
