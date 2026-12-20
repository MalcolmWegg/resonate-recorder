//! Live `rr-control` HTTP/WS LAN Companion & Stream Deck server, real `rr-playback` Auto-BPM
//! analysis, and real rolling-RAM Time-Machine rehearsal BWF capture.

use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crossbeam_channel::unbounded;
use rr_bwf::{
    BextChunk, BwfReader, BwfWriter, IxmlMetadata, SampleFormat, WavFormat, WriterConfig,
};
use rr_control::{BindMode, ControlAction, ControlStatus, HttpControlServer, HttpServerConfig};
use rr_playback::detect_bpm;
use serde::Serialize;
use tauri::State;

use crate::commands::SharedEngine;
use crate::engine_bridge::DesktopEngine;
use crate::types::UiTransportState;

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CompanionServerInfoDto {
    pub url: String,
    pub pin: String,
    pub qr_uri: String,
    pub running: bool,
}

pub struct SharedCompanionInfo(pub Arc<Mutex<CompanionServerInfoDto>>);

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveTimeMachineResultDto {
    pub wav_path: String,
    pub frames_written: u64,
    pub duration_secs: f64,
    pub used_live_buffer: bool,
}

fn build_control_status(engine: &DesktopEngine) -> ControlStatus {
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

fn dispatch_control_action(engine: &mut DesktopEngine, action: ControlAction) {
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
        _ => Ok(()),
    };
    match result {
        Ok(()) => engine.clear_banner("REMOTE"),
        Err(e) => engine.push_banner("WARNING", "REMOTE", &format!("Remote control: {e}")),
    }
    // Tell the UI to re-read backend state (it changed outside a UI command).
    engine.bump_state_rev();
}

/// Start the `rr-control` HTTP/WS LAN Companion & Stream Deck server off the audio thread.
pub fn spawn_lan_control_server(
    engine: Arc<Mutex<DesktopEngine>>,
) -> Arc<Mutex<CompanionServerInfoDto>> {
    let info = Arc::new(Mutex::new(CompanionServerInfoDto::default()));
    let info_clone = Arc::clone(&info);

    std::thread::spawn(move || {
        let (tx, rx) = unbounded();
        let server_res = HttpControlServer::start(
            HttpServerConfig {
                bind_mode: BindMode::LanOptIn,
                port: 8787,
                read_only_companion: false,
                initial_pin: None,
            },
            tx.clone(),
        )
        .or_else(|_| {
            HttpControlServer::start(
                HttpServerConfig {
                    bind_mode: BindMode::LocalhostOnly,
                    port: 0,
                    read_only_companion: false,
                    initial_pin: None,
                },
                tx,
            )
        });

        let Ok(server) = server_res else {
            return;
        };
        let addr = server.local_addr();
        let pin = server.current_pin();
        let qr = server.qr_pairing_uri();
        if let Ok(mut g) = info_clone.lock() {
            g.url = format!("http://{addr}");
            g.pin = pin;
            g.qr_uri = qr;
            g.running = true;
        }

        loop {
            while let Ok(ev) = rx.try_recv() {
                if let Ok(mut guard) = engine.lock() {
                    dispatch_control_action(&mut guard, ev.action);
                }
            }
            if let Ok(guard) = engine.lock() {
                let _ = server.update_status(build_control_status(&guard));
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    });

    info
}

#[tauri::command]
pub fn get_companion_info(
    info: State<'_, SharedCompanionInfo>,
) -> Result<CompanionServerInfoDto, String> {
    info.0
        .lock()
        .map(|g| g.clone())
        .map_err(|_| "companion info lock poisoned".into())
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
    Ok(est.bpm as f32)
}

#[tauri::command]
pub fn save_live_time_machine(
    engine: State<'_, SharedEngine>,
    duration_secs: Option<u32>,
) -> Result<LiveTimeMachineResultDto, String> {
    let guard = engine
        .0
        .lock()
        .map_err(|_| "engine lock poisoned".to_owned())?;
    let want_secs = duration_secs.unwrap_or(30).clamp(2, 60);
    let (live_buf, ch, sr) = guard.audio.live_dsp.snapshot_last_secs(want_secs);
    let used_live_buffer = !live_buf.is_empty();
    let (channels, sample_rate, samples) = if used_live_buffer {
        (ch.min(64) as u16, sr, live_buf)
    } else {
        (2_u16, 48_000_u32, vec![0.0_f32; 48_000 * 2 * 2])
    };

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
        wild_track: true,
        note: "Time-Machine Rehearsal Capture".into(),
        ..IxmlMetadata::default()
    };
    let mut writer = BwfWriter::create(
        &wav_path,
        WriterConfig::new(fmt, BextChunk::default(), ixml),
    )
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
