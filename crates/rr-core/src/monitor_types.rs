//! Public configuration & frame output types for [`crate::MonitorMatrix`].

use serde::{Deserialize, Serialize};

/// Dim attenuation (`-20 dB` = `0.1` linear).
pub const DIM_GAIN_LINEAR: f32 = 0.1;

/// Exclusive Headphone Monitor output source (`AUDIO_PIPELINE.md` §5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[repr(u8)]
pub enum MonitorSource {
    #[default]
    CartMixLr = 0,
    SoloBus = 1,
    PflBus = 2,
}

/// 3-Mode DVS Headphone Output Routing (`AUDIO_PIPELINE.md` §6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[repr(u8)]
pub enum HeadphoneOutputMode {
    /// Read-only downstream tap to laptop jack / USB DAC via lock-free ring + micro-ASRC.
    #[default]
    LocalWasapiTap = 0,
    /// Bidirectional DVS ASIO output Ch 1–2 (single clock domain, ~2–4 ms).
    DvsAsioOut = 1,
    /// Simultaneous DVS Out + local WASAPI backup/director feed.
    DualSimultaneous = 2,
}

/// Solo engagement behavior (Q11: Exclusive default).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[repr(u8)]
pub enum SoloMode {
    #[default]
    Exclusive = 0,
    Additive = 1,
}

/// Separate Comms Routing state (Q62).
///
/// INVARIANT: `private_line_active` routes comms mic STRICTLY to Boom Op / A2 IFB bus ONLY —
/// hard-blocked at the routing layer from ever reaching Mix L/R, Video Village, or any ISO track.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CommsState {
    pub slate_active: bool,
    pub private_line_active: bool,
    /// Q48: default `false` (Slate routes to Mix L/R + Video Village + HP; ISOs remain clean).
    pub print_slate_to_all_armed: bool,
}

/// Output stereo buses produced per sample frame by [`crate::MonitorMatrix::process_frame`].
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct MonitorFrameOut {
    pub headphone_l: f32,
    pub headphone_r: f32,
    pub cart_mix_l: f32,
    pub cart_mix_r: f32,
    pub video_village_l: f32,
    pub video_village_r: f32,
    /// Dedicated Boom Op / A2 IFB bus (the ONLY bus allowed to carry Private Line comms).
    pub boom_ifb: f32,
}
