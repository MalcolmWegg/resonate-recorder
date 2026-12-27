//! Radio mic receivers, after the documents their makers publish: Shure command strings
//! (Axient Digital, ULX-D, SLX-D) and Sennheiser SSC (EW-DX). Only what a receiver says itself
//! is shown; what it does not say is `None`.

mod sennheiser;
mod shure;

pub use sennheiser::EwDx;
pub use shure::Shure;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Below this charge the battery is told as low.
const LOW_PERCENT: u8 = 15;
/// Of five bars, when a receiver tells no percentage.
const LOW_BARS: u8 = 1;
/// Below this many minutes, when it tells neither.
const LOW_MINUTES: u16 = 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RadioMaker {
    /// Axient Digital, ULX-D and SLX-D: they tell which they are by what they send.
    #[default]
    Shure,
    /// EW-DX EM. From firmware 4 on only with its third-party access set to `Legacy`.
    Sennheiser,
}

impl RadioMaker {
    pub fn usual_port(self) -> u16 {
        match self {
            Self::Shure => 2202,
            Self::Sennheiser => 45,
        }
    }
}

/// One channel of a receiver.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RadioChannel {
    pub name: String,
    pub frequency_mhz: Option<f64>,
    /// At the better antenna.
    pub rf_dbm: Option<f32>,
    /// Those that hear the transmitter, as `AB`.
    pub antennas: Option<String>,
    /// Is a transmitter heard?
    pub linked: Option<bool>,
    pub battery_percent: Option<u8>,
    pub battery_bars: Option<u8>,
    pub battery_minutes: Option<u16>,
    pub muted: Option<bool>,
}

impl RadioChannel {
    pub fn battery_low(&self) -> bool {
        match (
            self.battery_percent,
            self.battery_bars,
            self.battery_minutes,
        ) {
            (Some(percent), _, _) => percent < LOW_PERCENT,
            (None, Some(bars), _) => bars <= LOW_BARS,
            (None, None, Some(minutes)) => minutes < LOW_MINUTES,
            _ => false,
        }
    }

    /// The transmitter is off or out of reach: what it said last is no longer so.
    fn gone(&mut self) {
        self.linked = Some(false);
        self.battery_percent = None;
        self.battery_bars = None;
        self.battery_minutes = None;
        self.muted = None;
    }
}

pub type RadioChannels = BTreeMap<u16, RadioChannel>;
