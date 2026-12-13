//! Length-prefixed JSON IPC wire protocol (`4-byte LE len + UTF-8 JSON`) with RFC 7396
//! `STATE_DELTA` JSON Merge Patch (`docs/RELIABILITY_AND_DPC.md` §1.2).

use std::io::{Read, Write};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{DaemonError, Result};
use crate::state::{DaemonAlert, DaemonStateSnapshot};

/// Current IPC wire protocol version.
pub const PROTOCOL_VERSION: u32 = 1;
/// Hard maximum IPC frame payload size (`16 MiB`) to prevent OOM on corrupt frames.
pub const MAX_FRAME_BYTES: usize = 16 * 1024 * 1024;

/// Top-level correlated IPC frame envelope (`seq_id` monotonically increasing per sender).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IpcEnvelope {
    pub seq_id: u64,
    pub message: IpcMessage,
}

/// UI -> Daemon commands (`RELIABILITY_AND_DPC.md` §1.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum DaemonCommand {
    ArmTrack {
        track_index: usize,
        armed: bool,
    },
    Record,
    Stop,
    SplitPart,
    MarkCue {
        label: String,
    },
    MarkFalseTake,
    SetSlate {
        scene: Option<String>,
        take: Option<u32>,
        roll: Option<String>,
        notes: Option<String>,
    },
    ResetDriver,
    CatchUpSync,
    RequestUiClose,
}

/// IPC message classes (`RELIABILITY_AND_DPC.md` §1.2).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum IpcMessage {
    Hello {
        client_name: String,
        protocol_version: u32,
        last_seen_delta_seq: Option<u64>,
    },
    Welcome {
        protocol_version: u32,
        session_id: String,
        current_delta_seq: u64,
    },
    StateFull {
        state: Box<DaemonStateSnapshot>,
    },
    StateDelta {
        delta_seq: u64,
        patch: Value,
    },
    Command {
        command: DaemonCommand,
    },
    Ack {
        ref_seq_id: u64,
        detail: Option<String>,
    },
    Nack {
        ref_seq_id: u64,
        code: String,
        reason: String,
    },
    Alert {
        alert: DaemonAlert,
    },
    Ping {
        ts_ms: u64,
    },
    Pong {
        ts_ms: u64,
    },
}

/// Encode and write one length-prefixed JSON frame (`4-byte LE u32 + JSON bytes`).
pub fn write_frame<W: Write>(writer: &mut W, envelope: &IpcEnvelope) -> Result<()> {
    let payload = serde_json::to_vec(envelope)?;
    if payload.len() > MAX_FRAME_BYTES {
        return Err(DaemonError::Protocol(format!(
            "outgoing frame {} bytes exceeds max {}",
            payload.len(),
            MAX_FRAME_BYTES
        )));
    }
    let len = payload.len() as u32;
    writer.write_all(&len.to_le_bytes())?;
    writer.write_all(&payload)?;
    writer.flush()?;
    Ok(())
}

/// Read and decode one length-prefixed JSON frame (`4-byte LE u32 + JSON bytes`).
pub fn read_frame<R: Read>(reader: &mut R) -> Result<IpcEnvelope> {
    let mut len_buf = [0u8; 4];
    reader.read_exact(&mut len_buf)?;
    let len = u32::from_le_bytes(len_buf) as usize;
    if len == 0 || len > MAX_FRAME_BYTES {
        return Err(DaemonError::Protocol(format!(
            "invalid incoming frame length {len} bytes"
        )));
    }
    let mut payload = vec![0u8; len];
    reader.read_exact(&mut payload)?;
    Ok(serde_json::from_slice(&payload)?)
}

/// RFC 7396 JSON Merge Patch application (`target` mutated in place by `patch`).
pub fn apply_json_merge_patch(target: &mut Value, patch: &Value) {
    if let Value::Object(patch_map) = patch {
        if !target.is_object() {
            *target = Value::Object(serde_json::Map::new());
        }
        if let Value::Object(target_map) = target {
            for (k, v) in patch_map {
                if v.is_null() {
                    target_map.remove(k);
                } else {
                    let entry = target_map.entry(k.clone()).or_insert(Value::Null);
                    apply_json_merge_patch(entry, v);
                }
            }
        }
    } else {
        *target = patch.clone();
    }
}

/// Compute a minimal RFC 7396 JSON Merge Patch transforming `before` into `after`.
pub fn compute_json_merge_patch(before: &Value, after: &Value) -> Value {
    match (before, after) {
        (Value::Object(b_map), Value::Object(a_map)) => {
            let mut diff = serde_json::Map::new();
            for (k, a_val) in a_map {
                match b_map.get(k) {
                    Some(b_val) if b_val == a_val => {}
                    Some(b_val) => {
                        diff.insert(k.clone(), compute_json_merge_patch(b_val, a_val));
                    }
                    None => {
                        diff.insert(k.clone(), a_val.clone());
                    }
                }
            }
            for k in b_map.keys() {
                if !a_map.contains_key(k) {
                    diff.insert(k.clone(), Value::Null);
                }
            }
            Value::Object(diff)
        }
        _ => after.clone(),
    }
}
