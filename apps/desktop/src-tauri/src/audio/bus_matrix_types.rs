//! Output bus matrix DTOs shared by the real-time mixer (`bus_matrix`) and Tauri IPC.

use serde::{Deserialize, Serialize};

pub const OUTPUT_BUS_COUNT: usize = 8;
pub const MAX_PHYSICAL_OUTPUTS: usize = 16;
pub const BUS_IFB_2: usize = 5;
pub const BUS_LTC: usize = 7;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputRouteDto {
    pub bus_index: usize,
    pub bus_id: String,
    pub bus_label: String,
    pub physical_channel: u16, // 1..=16, or 0 = unpatched
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackMixSendDto {
    pub index: usize,
    pub fader_db: f32,
    pub pan: f32, // -1.0 (L) .. 0.0 (C) .. +1.0 (R)
    /// The IFB feeds leave the strip before the fader (`true`) or after it. Recorded tracks
    /// are the raw input either way.
    #[serde(default)]
    pub ifb_pre: bool,
    pub send_mix: bool,
    pub send_ifb1: bool,
    pub send_ifb2: bool,
    pub mute: bool,
}

impl TrackMixSendDto {
    pub fn default_for(index: usize) -> Self {
        Self {
            index,
            fader_db: 0.0,
            pan: if index == 0 {
                -1.0
            } else if index == 1 {
                1.0
            } else {
                0.0
            },
            ifb_pre: false,
            send_mix: true,
            send_ifb1: index < 2,
            send_ifb2: (2..6).contains(&index),
            mute: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputMatrixStateDto {
    pub enabled: bool,
    /// Only LTC OUT is running: it came back by itself after a restart, the rest is off.
    pub ltc_only: bool,
    pub live_stream_active: bool,
    pub selected_device_id: Option<String>,
    pub selected_device_name: String,
    pub sample_rate: u32,
    pub output_channels: u16,
    pub bus_routes: Vec<OutputRouteDto>,
    pub track_sends: Vec<TrackMixSendDto>,
    /// Hardware input of the mixer's own mic (0-based), kept for SLATE and PRIVATE LINE.
    pub talkback_input: Option<usize>,
    pub slate_active: bool,
    pub private_line_active: bool,
    pub ltc_out_enabled: bool,
    pub thumper_out_enabled: bool,
    /// SLATE is recorded on all armed tracks, not only heard.
    pub slate_on_tracks: bool,
    pub master_mix_db: f32,
    pub status_message: String,
}

impl OutputMatrixStateDto {
    /// The outputs carry something: everything, or LTC alone.
    pub fn sounding(&self) -> bool {
        self.enabled || self.ltc_only
    }

    /// Timecode is really leaving the cart.
    pub fn sending_ltc(&self) -> bool {
        self.sounding()
            && self.ltc_out_enabled
            && self
                .bus_routes
                .get(BUS_LTC)
                .is_some_and(|r| (1..=self.output_channels).contains(&r.physical_channel))
    }

    /// Why PRIVATE LINE would not reach the boom op alone, if it would not.
    pub fn private_line_problem(&self) -> Option<String> {
        let out = match self.bus_routes.get(BUS_IFB_2) {
            Some(r) if r.physical_channel > 0 => r.physical_channel,
            _ => return Some("IFB 2 (Boom Op) is not patched to an output".into()),
        };
        if out > self.output_channels {
            return Some(format!("this interface has no OUT {out} for IFB 2"));
        }
        self.bus_routes
            .iter()
            .find(|r| r.bus_index != BUS_IFB_2 && r.physical_channel == out)
            .map(|r| {
                format!(
                    "IFB 2 shares OUT {out} with {}, so others would hear it",
                    r.bus_label
                )
            })
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputBusOptionsPatchDto {
    pub ltc_out_enabled: Option<bool>,
    pub thumper_out_enabled: Option<bool>,
    pub slate_on_tracks: Option<bool>,
    pub master_mix_db: Option<f32>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackMixSendPatchDto {
    pub index: usize,
    pub fader_db: Option<f32>,
    pub pan: Option<f32>,
    pub ifb_pre: Option<bool>,
    pub send_mix: Option<bool>,
    pub send_ifb1: Option<bool>,
    pub send_ifb2: Option<bool>,
    pub mute: Option<bool>,
}

impl TrackMixSendPatchDto {
    /// Changes nothing yet.
    pub fn of(index: usize) -> Self {
        Self {
            index,
            ..Self::default()
        }
    }
}

pub fn default_bus_routes() -> Vec<OutputRouteDto> {
    vec![
        OutputRouteDto {
            bus_index: 0,
            bus_id: "hp_l".into(),
            bus_label: "HP L (Monitor)".into(),
            physical_channel: 1,
        },
        OutputRouteDto {
            bus_index: 1,
            bus_id: "hp_r".into(),
            bus_label: "HP R (Monitor)".into(),
            physical_channel: 2,
        },
        OutputRouteDto {
            bus_index: 2,
            bus_id: "mix_l".into(),
            bus_label: "MIX L (Master)".into(),
            physical_channel: 3,
        },
        OutputRouteDto {
            bus_index: 3,
            bus_id: "mix_r".into(),
            bus_label: "MIX R (Master)".into(),
            physical_channel: 4,
        },
        OutputRouteDto {
            bus_index: 4,
            bus_id: "ifb_1".into(),
            bus_label: "IFB 1 (Director)".into(),
            physical_channel: 5,
        },
        OutputRouteDto {
            bus_index: 5,
            bus_id: "ifb_2".into(),
            bus_label: "IFB 2 (Boom Op)".into(),
            physical_channel: 6,
        },
        OutputRouteDto {
            bus_index: 6,
            bus_id: "thumper".into(),
            bus_label: "THUMPER / CLICK".into(),
            physical_channel: 7,
        },
        OutputRouteDto {
            bus_index: 7,
            bus_id: "ltc_out".into(),
            bus_label: "LTC OUT (SMPTE)".into(),
            physical_channel: 8,
        },
    ]
}
