//! What belongs to the take that rolls, or to the one that has just ended.

use crate::takes::take_journal::TakeJournal;

pub(crate) struct RollingTake {
    pub start_tc: String,
    /// The take is fed by a live capture stream, which is taken off it on STOP.
    pub live: bool,
    pub sample_rate: u32,
    /// Counters of the input as they were before this take.
    pub drop_base: u64,
    pub left_out_base: u64,
    pub restarts_base: u64,
    /// Description of the take, left on the drive if the app or the computer stops.
    pub journal: Option<TakeJournal>,
}

impl Default for RollingTake {
    fn default() -> Self {
        Self {
            start_tc: "00:00:00:00".into(),
            live: false,
            sample_rate: 48_000,
            drop_base: 0,
            left_out_base: 0,
            restarts_base: 0,
            journal: None,
        }
    }
}
