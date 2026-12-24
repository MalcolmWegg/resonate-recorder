//! Unified out-of-process `DaemonEngine` coordinating `rr-core`, `rr-bwf`, `rr-timecode`,
//! `rr-storage`, `rr-diagnostics`, and `rr-daemon` IPC with full UI crash survival.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::Arc;
use std::time::Duration;

use rr_bwf::{
    default_tracks, BextChunk, CueChunk, CuePoint, IxmlMetadata, WavFormat, WriterConfig,
    PRE_ROLL_MARKER_LABEL,
};
use rr_core::{
    create_audio_ring, AudioBackend, AudioRingConsumer, AudioStream, MeterBank, PreRollConfig,
    StreamConfig,
};
use rr_diagnostics::{
    create_jitter_monitor, DpcSeverity, JitterAnalyzer, JitterSummary, JitterThresholds,
    SetModeConfig, SetModeGuard,
};
use rr_storage::{
    render_take_path, MirrorPolicy, MirrorSession, MirrorSessionConfig, MirrorTakeSummary,
    TemplateContext, DEFAULT_PATH_TEMPLATE,
};
use rr_timecode::Timecode;

use crate::engine_config::{EngineConfig, EngineRtCallback};
use crate::error::Result;
use crate::ipc::IpcServer;
use crate::protocol::{IpcEnvelope, IpcMessage};
use crate::state::{AlertSeverity, DaemonStateSnapshot, StateStore, TransportState};

/// How often the ring is emptied while a take is being closed.
const DRAIN_EVERY: Duration = Duration::from_millis(20);

/// Out-of-process Crashproof Audio Recording Engine Daemon.
pub struct DaemonEngine {
    pub(crate) cfg: EngineConfig,
    stream: Box<dyn AudioStream>,
    consumer: AudioRingConsumer,
    jitter_analyzer: JitterAnalyzer,
    pub(crate) state: StateStore,
    pub(crate) mirror: Option<MirrorSession>,
    pub(crate) ipc: Option<IpcServer>,
    scratch: Vec<f32>,
    pre_roll_scratch: Vec<f32>,
    ipc_seq: u64,
    last_dpc_severity: DpcSeverity,
    _set_mode: SetModeGuard,
    stop_flag: Arc<AtomicBool>,
}

impl DaemonEngine {
    /// Initialize the engine, bind optional IPC server, and open the audio backend stream.
    pub fn open(
        cfg: EngineConfig,
        backend: &dyn AudioBackend,
        ipc: Option<IpcServer>,
        use_wall_clock_jitter: bool,
    ) -> Result<Self> {
        let ring_cfg = PreRollConfig::new(cfg.channels, cfg.sample_rate, cfg.pre_roll_secs)?;
        let (producer, consumer) = create_audio_ring(ring_cfg)?;
        let meters = MeterBank::new(cfg.channels, cfg.sample_rate)?;
        let (jitter_probe, jitter_analyzer) = create_jitter_monitor(
            cfg.buffer_frames,
            cfg.sample_rate,
            JitterThresholds::default(),
        );

        let period_us =
            (((cfg.buffer_frames as f64) / (cfg.sample_rate as f64)) * 1_000_000.0).round() as u64;
        let cb = EngineRtCallback {
            ring: producer,
            meters,
            jitter: jitter_probe,
            use_wall_clock_jitter,
            synthetic_ts_us: 0,
            period_us,
        };

        let mut stream_cfg = StreamConfig::default_cart("virtual-64ch");
        stream_cfg.sample_rate = cfg.sample_rate;
        stream_cfg.input_channels = cfg.channels;
        stream_cfg.output_channels = 2;
        stream_cfg.buffer_frames = cfg.buffer_frames;

        let mut stream = backend.open_stream(&stream_cfg, Box::new(cb))?;
        stream.start()?;

        let mut snap = DaemonStateSnapshot::new(&cfg.session_id, &cfg.project);
        snap.roll = cfg.roll.clone();
        snap.scene = cfg.scene.clone();
        snap.take = cfg.take;
        snap.sample_rate = cfg.sample_rate;
        snap.armed_channels = cfg.channels;
        snap.transport = TransportState::Armed;

        Ok(Self {
            scratch: vec![0.0_f32; cfg.buffer_frames * 8 * cfg.channels],
            pre_roll_scratch: Vec::new(),
            cfg,
            stream,
            consumer,
            jitter_analyzer,
            state: StateStore::new(snap)?,
            mirror: None,
            ipc,
            ipc_seq: 1,
            last_dpc_severity: DpcSeverity::Green,
            _set_mode: SetModeGuard::activate(SetModeConfig::default()),
            stop_flag: Arc::new(AtomicBool::new(false)),
        })
    }

    /// Start recording immediately, prepending buffered pre-roll frames and stamping WAV `cue `
    /// marker at the exact record-press offset (`MIXER_JUDGMENT.md` §4, Q9).
    pub fn start_recording(&mut self, record_tc: Timecode) -> Result<()> {
        if self.mirror.is_some() {
            return Ok(());
        }
        // Everything up to now is pre-roll. What stayed in the ring would come after the marker.
        let _ = self.pump_audio()?;
        let pre_roll_frames = self.consumer.take_pre_roll_into(&mut self.pre_roll_scratch);
        let rec_tref = record_tc
            .to_time_reference(self.cfg.frame_rate, self.cfg.sample_rate)
            .unwrap_or(0);
        let file_start_tref = rec_tref.saturating_sub(pre_roll_frames as u64);

        let fmt = WavFormat::new(
            self.cfg.channels as u16,
            self.cfg.sample_rate,
            self.cfg.sample_format,
        )?;
        let bext = BextChunk {
            time_reference: file_start_tref,
            ..BextChunk::default()
        };

        let take_label = rr_bwf::format_take(self.cfg.take);
        let mut ixml = IxmlMetadata {
            project: self.cfg.project.clone(),
            tape: self.cfg.roll.clone(),
            scene: self.cfg.scene.clone(),
            take: take_label,
            ..IxmlMetadata::default()
        };
        ixml.tracks = default_tracks(self.cfg.channels as u16);

        let mut bwf_cfg = WriterConfig::new(fmt, bext, ixml);
        bwf_cfg.flush_interval_secs = self.cfg.flush_interval_secs;
        if pre_roll_frames > 0 {
            bwf_cfg.cues = Some(CueChunk {
                points: vec![CuePoint {
                    id: 1,
                    sample_offset: pre_roll_frames as u32,
                    label: Some(PRE_ROLL_MARKER_LABEL.into()),
                }],
            });
        }

        let tpl_ctx = TemplateContext {
            project: self.cfg.project.clone(),
            roll: self.cfg.roll.clone(),
            scene: self.cfg.scene.clone(),
            take: self.cfg.take,
            wild_track: false,
            part_number: None,
            mono_track: None,
            date: "2026-12-13".into(),
            time: "000000".into(),
            sample_rate: self.cfg.sample_rate,
            bit_depth: self.cfg.sample_format.bits_per_sample(),
            channel_count: self.cfg.channels as u16,
            timecode: record_tc.format(self.cfg.frame_rate),
        };
        let abs_primary = render_take_path(&self.cfg.primary_root, DEFAULT_PATH_TEMPLATE, &tpl_ctx);
        let rel_path = abs_primary
            .strip_prefix(&self.cfg.primary_root)
            .unwrap_or(&abs_primary)
            .to_path_buf();

        let mut mcfg = MirrorSessionConfig::new(
            self.cfg.primary_root.clone(),
            self.cfg.backup_root.clone(),
            rel_path.clone(),
            &self.cfg.roll,
            bwf_cfg,
        );
        mcfg.policy = MirrorPolicy::Lenient;
        mcfg.queue_capacity_bytes = self.cfg.queue_capacity_bytes;
        mcfg.auto_split = self.cfg.auto_split;
        mcfg.primary_fault = self.cfg.primary_fault;
        mcfg.backup_fault = self.cfg.backup_fault;

        let mut session = MirrorSession::start(mcfg)?;
        if pre_roll_frames > 0 {
            // In pieces: one block of three seconds is 37 MB, held once more by every writer.
            for block in self.pre_roll_scratch.chunks(self.scratch.len().max(1)) {
                let _ = session.write_block(block)?;
            }
        }

        let p_str = abs_primary.to_string_lossy().to_string();
        let b_str = self
            .cfg
            .backup_root
            .as_ref()
            .map(|b| b.join(&rel_path).to_string_lossy().to_string());
        let tc_str = record_tc.format(self.cfg.frame_rate);

        self.mirror = Some(session);
        self.state.update(|s| {
            s.transport = TransportState::Recording;
            s.timecode = tc_str;
            s.frames_recorded = pre_roll_frames as u64;
            s.active_primary_file = Some(p_str);
            s.active_backup_file = b_str;
            s.backup_healthy = true;
            s.backup_needs_catchup = false;
        })?;
        self.broadcast_latest_delta();
        Ok(())
    }

    /// Stop recording, drain any queued frames from the ring, finalize Primary & Backup,
    /// increment Take counter (Q3), and return verified [`MirrorTakeSummary`].
    pub fn stop_recording(&mut self) -> Result<Option<MirrorTakeSummary>> {
        let _ = self.pump_audio()?;
        let Some(session) = self.mirror.take() else {
            return Ok(None);
        };
        let summary = self.finalize_beside_the_ring(session)?;
        self.cfg.take = self.cfg.take.saturating_add(1);
        self.state.update(|s| {
            s.transport = TransportState::Armed;
            s.take = self.cfg.take;
            s.active_primary_file = None;
            s.active_backup_file = None;
            s.backup_needs_catchup = summary.backup_needs_catchup;
            s.backup_healthy = !summary.backup_needs_catchup;
        })?;
        self.broadcast_latest_delta();
        Ok(Some(summary))
    }

    /// Closing and reading back a long take lasts longer than the ring is long, so the ring is
    /// emptied into the pre-roll of the next take meanwhile.
    fn finalize_beside_the_ring(&mut self, session: MirrorSession) -> Result<MirrorTakeSummary> {
        let (closing, closed) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("rr-finalize".into())
            .spawn(move || {
                let _ = closing.send(session.finalize());
            })?;
        loop {
            match closed.recv_timeout(DRAIN_EVERY) {
                Ok(summary) => return Ok(summary?),
                Err(RecvTimeoutError::Timeout) => {
                    let _ = self.pump_audio()?;
                }
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(std::io::Error::other("closing the take was cut off").into());
                }
            }
        }
    }

    /// Pump one iteration of audio drain, DPC jitter evaluation, and non-blocking IPC polling.
    pub fn tick(&mut self) -> Result<usize> {
        let frames = self.pump_audio()?;
        self.pump_diagnostics()?;
        self.pump_ipc()?;
        Ok(frames)
    }

    pub fn state_snapshot(&self) -> &DaemonStateSnapshot {
        self.state.snapshot()
    }

    pub fn ring_dropped_frames(&self) -> u64 {
        self.consumer.stats().frames_dropped()
    }

    pub fn stream_is_running(&self) -> bool {
        self.stream.is_running()
    }

    pub fn jitter_summary(&mut self) -> JitterSummary {
        self.jitter_analyzer.drain();
        self.jitter_analyzer.summary()
    }

    pub fn shutdown(&mut self) -> Result<()> {
        self.stop_flag.store(true, Ordering::Release);
        let _ = self.stop_recording()?;
        self.stream.stop()?;
        Ok(())
    }

    fn pump_audio(&mut self) -> Result<usize> {
        let ch = self.cfg.channels;
        let mut total_frames = 0usize;
        if let Some(mirror) = self.mirror.as_mut() {
            let mut backup_alert = None;
            loop {
                let popped = self.consumer.pop_interleaved(&mut self.scratch);
                if popped == 0 {
                    break;
                }
                total_frames += popped;
                if let Some(alert_msg) = mirror.write_block(&self.scratch[..popped * ch])? {
                    backup_alert = Some(alert_msg);
                }
            }
            if total_frames > 0 {
                let _ = self.state.update(|s| {
                    s.frames_recorded = s.frames_recorded.saturating_add(total_frames as u64);
                });
            }
            if let Some(msg) = backup_alert {
                let pos = self.state.snapshot().frames_recorded;
                let alert = self.state.push_alert(
                    AlertSeverity::Warning,
                    "BACKUP_DRIVE_FAILED",
                    msg,
                    Some(pos),
                )?;
                let _ = self.state.update(|s| {
                    s.backup_healthy = false;
                    s.backup_needs_catchup = true;
                });
                self.send_ipc(IpcMessage::Alert { alert });
            }
        } else {
            total_frames = self.consumer.pump_idle_pre_roll(&mut self.scratch);
        }
        Ok(total_frames)
    }

    fn pump_diagnostics(&mut self) -> Result<()> {
        if self.jitter_analyzer.drain() == 0 {
            return Ok(());
        }
        let summary = self.jitter_analyzer.summary();
        let _ = self.state.update(|s| {
            s.dpc_severity = summary.severity;
            s.dpc_peak_10s_us = summary.peak_10s_us;
            s.dpc_p99_60s_us = summary.p99_60s_us;
        });

        if summary.severity != DpcSeverity::Green && summary.severity != self.last_dpc_severity {
            let sev = if summary.severity == DpcSeverity::Critical {
                AlertSeverity::Critical
            } else {
                AlertSeverity::Warning
            };
            let alert = self.state.push_alert(
                sev,
                "DPC_JITTER_SPIKE",
                format!(
                    "DPC / JITTER spike detected: peak {} us, p99 {} us",
                    summary.peak_10s_us, summary.p99_60s_us
                ),
                Some(self.state.snapshot().frames_recorded),
            )?;
            self.send_ipc(IpcMessage::Alert { alert });
            self.broadcast_latest_delta();
        }
        self.last_dpc_severity = summary.severity;
        Ok(())
    }

    pub(crate) fn send_ipc(&mut self, message: IpcMessage) {
        let Some(ref mut ipc) = self.ipc else {
            return;
        };
        let env = IpcEnvelope {
            seq_id: self.ipc_seq,
            message,
        };
        self.ipc_seq = self.ipc_seq.saturating_add(1);
        let _ = ipc.send(&env);
    }

    pub(crate) fn broadcast_latest_delta(&mut self) {
        let latest = self.state.current_delta_seq();
        if latest == 0 {
            return;
        }
        if let Some(deltas) = self.state.deltas_since(latest - 1) {
            for d in deltas {
                self.send_ipc(IpcMessage::StateDelta {
                    delta_seq: d.delta_seq,
                    patch: d.patch,
                });
            }
        }
    }
}
