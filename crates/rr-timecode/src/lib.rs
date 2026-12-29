//! `rr-timecode`: LTC made and read in all six film and TV frame rates, exact pull-down sums, a
//! time of day clock that follows the computer smoothly, timecode over MIDI, user bits, and when Auto-Roll rolls.

pub mod auto_roll;
pub mod error;
pub mod framerate;
pub mod ltc_decode;
pub mod ltc_frame;
pub mod ltc_shape;
pub mod ltc_synth;
pub mod mtc;
pub mod tod;
pub mod types;
pub mod user_bits;

pub use auto_roll::{AutoRollAction, AutoRollConfig, AutoRollMachine, AutoRollState};
pub use error::{Result, TimecodeError};
pub use framerate::FrameRate;
pub use ltc_decode::{DecodedLtcFrame, DecoderState, LtcDecoder};
pub use ltc_frame::{LtcFrame, LTC_SYNC_WORD};
pub use ltc_shape::LtcShape;
pub use ltc_synth::{LtcSynth, DEFAULT_SLEW_SAMPLES};
pub use mtc::{MtcReader, MtcTime};
pub use tod::{
    TodClock, TodConfig, DEFAULT_LPF_TAU_SECS, DEFAULT_SYNC_INTERVAL_SECS, MAX_CORRECTION_PPM,
};
pub use types::{Timecode, TimecodeFrame, TimecodeSource};
pub use user_bits::UserBits;
