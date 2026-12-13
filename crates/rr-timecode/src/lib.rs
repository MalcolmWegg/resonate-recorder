//! `rr-timecode` — SMPTE 12M LTC synthesizer & zero-alloc decoder across all 6 film/TV framerates,
//! exact `u128` pull-down math, Time-of-Day clock with smooth drift compensation, MTC parser,
//! wireless BLE timecode trait, Auto-Roll state machine, and LTC vs. sample-clock drift monitor.

pub mod auto_roll;
pub mod ble;
pub mod drift;
pub mod error;
pub mod framerate;
pub mod ltc_decode;
pub mod ltc_frame;
pub mod ltc_synth;
pub mod mtc;
pub mod tod;
pub mod types;
pub mod user_bits;

pub use auto_roll::{AutoRollAction, AutoRollConfig, AutoRollMachine, AutoRollState};
pub use ble::{
    encode_ble_timecode_payload, parse_ble_timecode_payload, BleDeviceKind, BleTimecodeDevice,
    BleTimecodeEvent, BleTimecodeProvider, MockBleTimecodeProvider,
};
pub use drift::{
    check_fps_mismatch, DriftMeasurement, DriftMonitor, DriftSeverity, FpsMismatch,
    DRIFT_AUTO_SPLIT_FRAMES, DRIFT_CRITICAL_FRAMES, DRIFT_WARNING_FRAMES,
};
pub use error::{Result, TimecodeError};
pub use framerate::FrameRate;
pub use ltc_decode::{DecodedLtcFrame, DecoderState, LtcDecoder};
pub use ltc_frame::{LtcFrame, LTC_SYNC_WORD, LTC_SYNC_WORD_INVERTED, LTC_SYNC_WORD_REVERSE};
pub use ltc_synth::{LtcSynth, DEFAULT_SLEW_SAMPLES};
pub use mtc::{encode_full_frame_sysex, encode_quarter_frames, MtcParser, MtcRate};
pub use tod::{
    FreeRunFallback, TodClock, TodConfig, DEFAULT_LPF_TAU_SECS, DEFAULT_SYNC_INTERVAL_SECS,
    MAX_CORRECTION_PPM,
};
pub use types::{Timecode, TimecodeFrame, TimecodeSource};
pub use user_bits::UserBits;

/// Return the canonical crate identifier.
pub fn crate_name() -> &'static str {
    "rr-timecode"
}
