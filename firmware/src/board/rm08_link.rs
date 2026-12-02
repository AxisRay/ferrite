//! The RM-08's link task (in place of the RT-950's `tasks/link.rs`, picked by `tasks/mod.rs`): nothing to link over yet.
//!
//! - No cable: the RT-950's cable is UART4, which on the RM-08 is the hand mic's line (`board::MIC_RX`). The input
//!   task listens on it; nothing is ever sent on it (HW.md rule 4). The RM-08's own link, over USB, comes later.
//! - No Bluetooth: the RT-950's link speaks to its BT513, and the RM-08's module is another one with another command
//!   set (~/Code/rm08/FINDINGS.md). It stays powered down (PB9 low, PA3 low, USART1 off) whatever 0 9 2 1 says.
//!
//! What the UI task writes for a port (the terminal's rows, link answers, the bench's Bluetooth queries) is taken here
//! and dropped, as a cable with nothing on its far end would, so no writer waits for room that never comes.

use crate::chan::{BT_OUT, TERM_OUT, TERM_WAKE};
use embassy_time::Timer;

#[embassy_executor::task]
pub async fn task() {
    loop {
        let mut took = false;
        // Taken with the rings' consumer side (`get`), as the RT-950's link task does: the writers may be mid-line.
        while TERM_OUT.get().is_some() {
            took = true;
        }
        while BT_OUT.get().is_some() {}
        if took {
            TERM_WAKE.signal(()); // room again: the terminal may have rows waiting
        }
        Timer::after_millis(50).await;
    }
}
