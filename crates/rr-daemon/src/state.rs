//! Daemon single-source-of-truth state snapshot, alert history, Q56 close guard,
//! and bounded 10,000-entry `STATE_DELTA` ring buffer (`docs/RELIABILITY_AND_DPC.md` §1.3).

use std::collections::VecDeque;

use rr_diagnostics::DpcSeverity;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{DaemonError, Result};
use crate::protocol::compute_json_merge_patch;

/// Bounded delta history retained by the daemon for fast UI resync (`RELIABILITY_AND_DPC.md` §1.3).
pub const DELTA_RING_CAPACITY: usize = 10_000;

/// Authoritative transport state owned solely by `rr-daemon`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum TransportState {
    #[default]
    Idle,
    Armed,
    PreRoll,
    Recording,
    Recovering,
}

/// UI connection liveness tracked by the daemon (`RELIABILITY_AND_DPC.md` §1.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum UiLinkState {
    #[default]
    Disconnected,
    Connected,
    Degraded,
}

/// Alert severity matching `DESIGN_PHILOSOPHY.md` §2 color semantics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AlertSeverity {
    Info,
    Warning,
    Critical,
}

/// Asynchronous daemon alert sent over IPC and logged to Sound Report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DaemonAlert {
    pub id: u64,
    pub severity: AlertSeverity,
    pub code: String,
    pub message: String,
    pub sample_position: Option<u64>,
    pub timecode: Option<String>,
}

/// Complete serializable daemon state snapshot sent in `STATE_FULL`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DaemonStateSnapshot {
    pub session_id: String,
    pub transport: TransportState,
    pub ui_link: UiLinkState,
    pub project: String,
    pub roll: String,
    pub scene: String,
    pub take: u32,
    pub wild_track: bool,
    pub notes: String,
    pub sample_rate: u32,
    pub armed_channels: usize,
    pub timecode: String,
    pub frames_recorded: u64,
    pub active_primary_file: Option<String>,
    pub active_backup_file: Option<String>,
    pub backup_healthy: bool,
    pub backup_needs_catchup: bool,
    pub dpc_severity: DpcSeverity,
    pub dpc_peak_10s_us: u64,
    pub dpc_p99_60s_us: u64,
    pub alerts: Vec<DaemonAlert>,
}

impl DaemonStateSnapshot {
    pub fn new(session_id: impl Into<String>, project: impl Into<String>) -> Self {
        Self {
            session_id: session_id.into(),
            transport: TransportState::Idle,
            ui_link: UiLinkState::Disconnected,
            project: project.into(),
            roll: "S001".into(),
            scene: "1".into(),
            take: 1,
            wild_track: false,
            notes: String::new(),
            sample_rate: 48_000,
            armed_channels: 64,
            timecode: "00:00:00:00".into(),
            frames_recorded: 0,
            active_primary_file: None,
            active_backup_file: None,
            backup_healthy: true,
            backup_needs_catchup: false,
            dpc_severity: DpcSeverity::Green,
            dpc_peak_10s_us: 0,
            dpc_p99_60s_us: 0,
            alerts: Vec::new(),
        }
    }

    /// Q56 Accidental Close Guard: block UI close while recording is active.
    pub fn check_ui_close_allowed(&self) -> Result<()> {
        if self.transport == TransportState::Recording {
            Err(DaemonError::RecordingActiveGuard(
                "RECORDING ACTIVE — STOP BEFORE CLOSING".into(),
            ))
        } else {
            Ok(())
        }
    }
}

/// Stored state delta entry in the 10,000-entry ring buffer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecordedDelta {
    pub delta_seq: u64,
    pub patch: Value,
}

/// Manages authoritative [`DaemonStateSnapshot`] plus the 10,000-entry RFC 7396 delta ring.
pub struct StateStore {
    current: DaemonStateSnapshot,
    current_json: Value,
    deltas: VecDeque<RecordedDelta>,
    next_delta_seq: u64,
    next_alert_id: u64,
}

impl StateStore {
    pub fn new(initial: DaemonStateSnapshot) -> Result<Self> {
        let current_json = serde_json::to_value(&initial)?;
        Ok(Self {
            current: initial,
            current_json,
            deltas: VecDeque::with_capacity(256),
            next_delta_seq: 1,
            next_alert_id: 1,
        })
    }

    pub fn snapshot(&self) -> &DaemonStateSnapshot {
        &self.current
    }

    pub fn current_delta_seq(&self) -> u64 {
        self.next_delta_seq.saturating_sub(1)
    }

    /// Mutate daemon state, compute RFC 7396 patch, and push into the 10,000-entry delta ring.
    pub fn update<F>(&mut self, mutator: F) -> Result<Option<RecordedDelta>>
    where
        F: FnOnce(&mut DaemonStateSnapshot),
    {
        mutator(&mut self.current);
        let next_json = serde_json::to_value(&self.current)?;
        let patch = compute_json_merge_patch(&self.current_json, &next_json);
        let is_empty = patch.as_object().is_some_and(|m| m.is_empty());
        if is_empty {
            return Ok(None);
        }
        self.current_json = next_json;
        let seq = self.next_delta_seq;
        self.next_delta_seq = self.next_delta_seq.saturating_add(1);
        let rec = RecordedDelta {
            delta_seq: seq,
            patch,
        };
        if self.deltas.len() >= DELTA_RING_CAPACITY {
            self.deltas.pop_front();
        }
        self.deltas.push_back(rec.clone());
        Ok(Some(rec))
    }

    /// Record a new [`DaemonAlert`] into state history and return it.
    pub fn push_alert(
        &mut self,
        severity: AlertSeverity,
        code: impl Into<String>,
        message: impl Into<String>,
        sample_position: Option<u64>,
    ) -> Result<DaemonAlert> {
        let alert = DaemonAlert {
            id: self.next_alert_id,
            severity,
            code: code.into(),
            message: message.into(),
            sample_position,
            timecode: Some(self.current.timecode.clone()),
        };
        self.next_alert_id = self.next_alert_id.saturating_add(1);
        let a_clone = alert.clone();
        self.update(|s| {
            if s.alerts.len() >= 256 {
                s.alerts.remove(0);
            }
            s.alerts.push(a_clone);
        })?;
        Ok(alert)
    }

    /// Return deltas strictly newer than `last_seen_seq`, or `None` if client fell behind the ring
    /// and must perform a `STATE_FULL` resync.
    pub fn deltas_since(&self, last_seen_seq: u64) -> Option<Vec<RecordedDelta>> {
        let latest = self.current_delta_seq();
        if last_seen_seq >= latest {
            return Some(Vec::new());
        }
        let oldest = self.deltas.front()?.delta_seq;
        if last_seen_seq + 1 < oldest {
            return None;
        }
        Some(
            self.deltas
                .iter()
                .filter(|d| d.delta_seq > last_seen_seq)
                .cloned()
                .collect(),
        )
    }
}
