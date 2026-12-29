//! Remote-control action dispatch + status for the LAN Companion, real `rr-playback` Auto-BPM
//! analysis, and real rolling-RAM Time-Machine rehearsal BWF capture.

use rr_bwf::{BwfReader, BwfWriter, IxmlMetadata, SampleFormat, WavFormat, WriterConfig};
use rr_control::{ControlAction, ControlStatus};
use rr_playback::detect_bpm;
use serde::Serialize;
use std::fs;
use std::path::PathBuf;
use tauri::State;

use crate::audio::bus_matrix_types::TrackMixSendPatchDto as MixSend;
use crate::audio::talk_commands::TalkKey;
use crate::cart::commands::SharedEngine;
use crate::cart::engine_bridge::DesktopEngine;
use crate::cart::types::UiTransportState;
use crate::takes::take_ops_bridge::{edit_take, RetagTakeReq};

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
    }
}

/// Circle the newest finished take, or take the circle away. Its files follow in the background.
fn circle_newest(engine: &mut DesktopEngine) -> Result<(), String> {
    let newest = engine.state.takes.first();
    let newest = newest.ok_or("there is no take to circle")?;
    let edit = RetagTakeReq {
        take_id: newest.id.clone(),
        circled: Some(!newest.circled),
        ..RetagTakeReq::default()
    };
    let take = edit_take(&mut engine.state, edit)?;
    let folder = std::path::PathBuf::from(engine.recorder_primary_dir());
    crate::takes::persistence_bridge::persist_take_and_manifest(&take, &engine.state, &folder);
    Ok(())
}

/// Apply a remote action. Returns the id of a take that this action just finished or marked
/// (so the caller can tag its files and start the SHA-256 verification), if any.
pub(crate) fn dispatch_control_action(
    engine: &mut DesktopEngine,
    action: ControlAction,
) -> Option<String> {
    let newest_before = engine.state.takes.first().map(|t| t.id.clone());
    // Marking a stopped take as false changes its files too.
    let marks_file = matches!(
        action,
        ControlAction::MarkFalseTake | ControlAction::MarkCircle
    );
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
        ControlAction::SetTrackSolo { track, solo } => {
            if engine
                .state
                .tracks
                .get(track)
                .is_some_and(|t| t.solo != solo)
            {
                engine.set_track_solo(track, true);
            }
            Ok(())
        }
        ControlAction::ClearSolos => {
            engine.state.tracks.iter_mut().for_each(|t| t.solo = false);
            Ok(())
        }
        ControlAction::MarkWildTrack => {
            let wild = !engine.state.wild_armed;
            engine.set_slate(None, None, None, None, Some(wild))
        }
        ControlAction::MarkCircle => circle_newest(engine),
        ControlAction::UpdateMetadata(p) if p.circled.is_none() && p.false_take.is_none() => {
            engine.set_slate(p.scene, p.take, p.roll, p.notes, p.wild_track)
        }
        ControlAction::SetTrackName { track, name } => {
            crate::takes::take_ops_bridge::set_track_name_state(&mut engine.state, track, name)
        }
        ControlAction::SlatePtt { active } => engine.set_talk(TalkKey::Slate, active),
        ControlAction::SlateLatchToggle => engine.toggle_talk(TalkKey::Slate),
        ControlAction::PrivateLinePtt { active } => engine.set_talk(TalkKey::PrivateLine, active),
        ControlAction::PrivateLineLatchToggle => engine.toggle_talk(TalkKey::PrivateLine),
        ControlAction::SetTrackGain { track, gain_db } => engine.set_mix_send(&MixSend {
            fader_db: Some(gain_db),
            ..MixSend::of(track)
        }),
        ControlAction::SetTrackMute { track, mute } => engine.set_mix_send(&MixSend {
            mute: Some(mute),
            ..MixSend::of(track)
        }),
        // Never let a button look as if it had worked.
        other => Err(format!("{other:?} is not possible by remote control")),
    };
    match result {
        Ok(()) => engine.clear_banner("REMOTE"),
        Err(e) => engine.push_banner("WARNING", "REMOTE", &format!("Remote control: {e}")),
    }
    // Tell the UI to re-read backend state (it changed outside a UI command).
    engine.bump_state_rev();
    let newest = engine.state.takes.first().map(|t| t.id.clone());
    (marks_file || newest != newest_before)
        .then_some(newest)
        .flatten()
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
    let mut guard = crate::system::stay_alive::lock(&engine.0);
    let want_secs = duration_secs.unwrap_or(30).clamp(2, 60);
    // Sound and position under one lock, or the TimeReference is a block off.
    let (live_buf, ch, sr, end_abs) = guard.audio.live_dsp.snapshot_tail(want_secs);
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
        tracks: crate::takes::always_record_rescue::input_tracks(channels),
        speed: crate::takes::recorder_meta::speed_info(&guard.state.fps, sample_rate),
        ..IxmlMetadata::default()
    };
    let frames = (samples.len() / usize::from(channels.max(1))) as u64;
    let day = crate::timecode::tc_clock::tc_day_samples(
        crate::timecode::tc_clock::parse_frame_rate(&guard.state.fps),
        sample_rate,
    );
    let end_tr = guard.capture_time_reference(end_abs);
    let bext = crate::takes::recorder_meta::bext_from(
        frames as f64 / f64::from(sample_rate.max(1)),
        (end_tr + day - frames % day) % day,
    );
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_buttons_work_or_say_that_they_cannot() {
        let dir = std::env::temp_dir().join(format!("rr-remote-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut e = DesktopEngine::new();
        assert!(e.set_storage_paths(dir.display().to_string(), None).is_ok());
        let mut take = crate::cart::seed::test_take();
        take.circled = false;
        e.state.takes.insert(0, take);

        dispatch_control_action(&mut e, ControlAction::MarkWildTrack);
        assert!(e.state.wild_armed, "WILD did nothing");
        dispatch_control_action(&mut e, ControlAction::MarkCircle);
        assert!(e.state.takes[0].circled, "circle did nothing");
        for _ in 0..2 {
            let solo = ControlAction::SetTrackSolo {
                track: 0,
                solo: true,
            };
            dispatch_control_action(&mut e, solo);
            assert!(e.state.tracks[0].solo, "solo ON sent twice");
        }
        let gain_db = -7.0;
        dispatch_control_action(&mut e, ControlAction::SetTrackGain { track: 2, gain_db });
        let mute = true;
        dispatch_control_action(&mut e, ControlAction::SetTrackMute { track: 2, mute });
        let send = e.audio_out.snapshot().track_sends[2].clone();
        assert_eq!((send.fader_db, send.mute), (-7.0, true));
        let gain_db = f32::NAN;
        dispatch_control_action(&mut e, ControlAction::SetTrackGain { track: 2, gain_db });
        let send = e.audio_out.snapshot().track_sends[2].clone();
        assert_eq!(send.fader_db, -7.0, "no number, no change");
        assert!(e.state.tracks[2].mute, "the track list shows it");
        dispatch_control_action(&mut e, ControlAction::ClearSolos);
        assert!(e.state.tracks.iter().all(|t| !t.solo));
        assert!(!e.state.banners.iter().any(|b| b.code == "REMOTE"));
        dispatch_control_action(&mut e, ControlAction::Play);
        assert!(e.state.banners.iter().any(|b| b.code == "REMOTE"));
        let _ = fs::remove_dir_all(&dir);
    }
}
