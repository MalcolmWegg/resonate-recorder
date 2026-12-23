//! Remote-control action dispatch + status for the LAN Companion, real `rr-playback` Auto-BPM
//! analysis, and real rolling-RAM Time-Machine rehearsal BWF capture.

use rr_bwf::{
    BextChunk, BwfReader, BwfWriter, IxmlMetadata, SampleFormat, WavFormat, WriterConfig,
};
use rr_control::{ControlAction, ControlStatus};
use rr_playback::detect_bpm;
use serde::Serialize;
use std::fs;
use std::path::PathBuf;
use tauri::State;

use crate::commands::SharedEngine;
use crate::engine_bridge::DesktopEngine;
use crate::talk_commands::TalkKey;
use crate::types::UiTransportState;

/// Below this autocorrelation confidence the file has no usable beat (e.g. a steady tone).
const MIN_BPM_CONFIDENCE: f32 = 0.2;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveTimeMachineResultDto {
    pub wav_path: String,
    pub frames_written: u64,
    pub duration_secs: f64,
    pub used_live_buffer: bool,
}

pub(crate) fn build_control_status(engine: &DesktopEngine) -> ControlStatus {
    let s = &engine.state;
    let armed = s
        .tracks
        .iter()
        .filter(|t| t.armed && !t.ltc_channel)
        .count() as u16;
    ControlStatus {
        recording: s.transport == UiTransportState::Recording,
        transport_state: match s.transport {
            UiTransportState::Idle => "IDLE".into(),
            UiTransportState::PreRoll => "PRE_ROLL".into(),
            UiTransportState::Recording => "RECORDING".into(),
        },
        timecode: s.timecode.clone(),
        fps: s.fps.clone(),
        roll: s.roll.clone(),
        scene: s.scene.clone(),
        take: s.take,
        notes: s.notes.clone(),
        circled: s.takes.first().map(|t| t.circled).unwrap_or(false),
        wild_track: s.wild_armed,
        false_take: s.takes.first().map(|t| t.false_take).unwrap_or(false),
        armed_tracks: armed,
        total_tracks: s.tracks.len() as u16,
        primary_drive_ok: s.drives.first().map(|d| d.status == "OK").unwrap_or(true),
        backup_drive_ok: s.drives.get(1).map(|d| d.status == "OK").unwrap_or(true),
        slate_active: s.monitor.slate_active,
        private_line_active: s.monitor.private_line_active,
        tone_active: s.tone_active,
        dpc_healthy: s.dpc_severity != "RED",
        meter_peaks_dbfs: Vec::new(),
        rf_channels: Vec::new(),
    }
}

/// Apply a remote action. Returns the id of a take that this action just finished (so the
/// caller can start its SHA-256 verification), if any.
pub(crate) fn dispatch_control_action(
    engine: &mut DesktopEngine,
    action: ControlAction,
) -> Option<String> {
    let newest_before = engine.state.takes.first().map(|t| t.id.clone());
    let result: Result<(), String> = match action {
        ControlAction::Record => engine.start_record().map(|_| ()),
        ControlAction::Stop => engine.stop_record().map(|_| ()),
        ControlAction::ToggleRecord => {
            if engine.state.transport == UiTransportState::Recording {
                engine.stop_record().map(|_| ())
            } else {
                engine.start_record().map(|_| ())
            }
        }
        ControlAction::MarkFalseTake => engine.mark_false_take().map(|_| ()),
        ControlAction::SceneStepLetter => engine.step_scene("letter").map(|_| ()),
        ControlAction::SceneStepNumber => engine.step_scene("number").map(|_| ()),
        ControlAction::TakeIncrement => {
            let next = engine.state.take.saturating_add(1);
            engine.set_slate(None, Some(next), None, None, None)
        }
        ControlAction::TakeDecrement => {
            let next = engine.state.take.saturating_sub(1).max(1);
            engine.set_slate(None, Some(next), None, None, None)
        }
        ControlAction::ToggleTone => {
            engine.toggle_tone();
            Ok(())
        }
        ControlAction::SetTrackArm { track, armed } => {
            engine.set_track_arm(track, armed).map(|_| ())
        }
        ControlAction::SetTrackSolo { track, .. } => {
            engine.set_track_solo(track, true);
            Ok(())
        }
        ControlAction::SetTrackName { track, name } => {
            crate::take_ops_bridge::set_track_name_state(&mut engine.state, track, name)
        }
        ControlAction::SlatePtt { active } => engine.set_talk(TalkKey::Slate, active),
        ControlAction::SlateLatchToggle => engine.toggle_talk(TalkKey::Slate),
        ControlAction::PrivateLinePtt { active } => engine.set_talk(TalkKey::PrivateLine, active),
        ControlAction::PrivateLineLatchToggle => engine.toggle_talk(TalkKey::PrivateLine),
        _ => Ok(()),
    };
    match result {
        Ok(()) => engine.clear_banner("REMOTE"),
        Err(e) => engine.push_banner("WARNING", "REMOTE", &format!("Remote control: {e}")),
    }
    // Tell the UI to re-read backend state (it changed outside a UI command).
    engine.bump_state_rev();
    let newest = engine.state.takes.first().map(|t| t.id.clone());
    (newest != newest_before).then_some(newest).flatten()
}

#[tauri::command]
pub fn detect_wav_bpm(file_path: String) -> Result<f32, String> {
    let mut reader = BwfReader::open(&file_path).map_err(|e| format!("open WAV: {e}"))?;
    let channels = usize::from(reader.metadata().format.channels.max(1));
    let sr = reader.metadata().format.sample_rate;
    let max_frames = (sr as usize * 30).min(reader.metadata().frame_count as usize);
    let mut buf = Vec::with_capacity(max_frames * channels);
    reader
        .read_frames_f32(max_frames, &mut buf)
        .map_err(|e| format!("read WAV frames: {e}"))?;
    let est = detect_bpm(&buf, channels, sr).map_err(|e| format!("BPM detect: {e}"))?;
    if est.confidence < MIN_BPM_CONFIDENCE {
        return Err("No clear tempo detected in this file — tap the tempo instead".into());
    }
    Ok(est.bpm as f32)
}

#[tauri::command]
pub fn save_live_time_machine(
    engine: State<'_, SharedEngine>,
    duration_secs: Option<u32>,
) -> Result<LiveTimeMachineResultDto, String> {
    let mut guard = engine
        .0
        .lock()
        .map_err(|_| "engine lock poisoned".to_owned())?;
    let want_secs = duration_secs.unwrap_or(30).clamp(2, 60);
    let end_abs = guard.audio.live_dsp.abs_frames();
    let (live_buf, ch, sr) = guard.audio.live_dsp.snapshot_last_secs(want_secs);
    if live_buf.is_empty() || ch == 0 {
        return Err(
            "No live input is buffered — select an audio interface before saving the Time-Machine"
                .into(),
        );
    }
    let used_live_buffer = true;
    let channels = ch.min(64) as u16;
    let (sample_rate, samples) = (sr, live_buf);

    let primary_dir = PathBuf::from(guard.recorder.storage_paths().primary_dir);
    let roll_dir = primary_dir.join(&guard.state.roll);
    fs::create_dir_all(&roll_dir).map_err(|e| format!("mkdir roll dir: {e}"))?;
    let wav_path = rr_bwf::resolve_collision(&roll_dir.join(format!(
        "{}_T{:02}_TIMEMACHINE.WAV",
        rr_bwf::sanitize_component(&guard.state.scene),
        guard.state.take
    )));

    let fmt = WavFormat::new(channels, sample_rate, SampleFormat::Pcm24)
        .map_err(|e| format!("wav format: {e}"))?;
    let ixml = IxmlMetadata {
        project: guard.state.project.clone(),
        scene: guard.state.scene.clone(),
        take: format!("{:02}", guard.state.take),
        tape: guard.state.roll.clone(),
        ubits: guard.state.user_bits.clone(),
        wild_track: true,
        note: "Time-Machine Rehearsal Capture".into(),
        tracks: crate::always_record_rescue::input_tracks(channels),
        ..IxmlMetadata::default()
    };
    let frames = (samples.len() / usize::from(channels.max(1))) as u64;
    let day = crate::tc_clock::tc_day_samples(
        crate::tc_clock::parse_frame_rate(&guard.state.fps),
        sample_rate,
    );
    let end_tr = guard.capture_time_reference(end_abs);
    let bext = BextChunk {
        time_reference: (end_tr + day - frames % day) % day,
        ..BextChunk::default()
    };
    let mut writer = BwfWriter::create(&wav_path, WriterConfig::new(fmt, bext, ixml))
        .map_err(|e| format!("create Time-Machine WAV: {e}"))?;
    writer
        .write_interleaved_f32(&samples)
        .map_err(|e| format!("write Time-Machine frames: {e}"))?;
    let frames_written = writer.frames_written();
    writer
        .finalize()
        .map_err(|e| format!("finalize Time-Machine WAV: {e}"))?;

    Ok(LiveTimeMachineResultDto {
        wav_path: wav_path.to_string_lossy().into_owned(),
        frames_written,
        duration_secs: frames_written as f64 / f64::from(sample_rate.max(1)),
        used_live_buffer,
    })
}
