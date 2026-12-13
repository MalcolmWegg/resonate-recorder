//! Deterministic headless Virtual Audio Backend for Linux CI, stress/soak tests,
//! LTC signal generation, and CT-111-D callback jitter / wedge fault injection.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::backend::{
    AudioBackend, AudioCallback, AudioStream, BackendKind, DeviceDirection, DeviceInfo,
    StreamConfig, SUPPORTED_SAMPLE_RATES,
};
use crate::error::{CoreError, Result};
use crate::virtual_signal::ChannelGenerator;
pub use crate::virtual_signal::{
    VirtualBackendConfig, VirtualFaultMode, VirtualPacing, VirtualSignal,
};

/// Headless virtual audio backend (`--features virtual-backend`, default on).
#[derive(Debug, Clone)]
pub struct VirtualAudioBackend {
    config: VirtualBackendConfig,
    frames_counter: Arc<AtomicU64>,
}

impl Default for VirtualAudioBackend {
    fn default() -> Self {
        Self::new(VirtualBackendConfig::default())
    }
}

impl VirtualAudioBackend {
    pub fn new(config: VirtualBackendConfig) -> Self {
        Self {
            config,
            frames_counter: Arc::new(AtomicU64::new(0)),
        }
    }
}

impl AudioBackend for VirtualAudioBackend {
    fn name(&self) -> &'static str {
        "Virtual"
    }

    fn kind(&self) -> BackendKind {
        BackendKind::Virtual
    }

    fn enumerate_devices(&self) -> Result<Vec<DeviceInfo>> {
        Ok(vec![DeviceInfo {
            id: "virtual-64ch".to_string(),
            name: "Resonate Virtual 64ch Test Interface".to_string(),
            backend: BackendKind::Virtual,
            direction: DeviceDirection::Duplex,
            max_input_channels: 512,
            max_output_channels: 64,
            supported_sample_rates: SUPPORTED_SAMPLE_RATES.to_vec(),
            default_sample_rate: 48_000,
            is_default: true,
        }])
    }

    fn open_stream(
        &self,
        config: &StreamConfig,
        callback: Box<dyn AudioCallback>,
    ) -> Result<Box<dyn AudioStream>> {
        config.validate()?;
        Ok(Box::new(VirtualStream {
            stream_cfg: config.clone(),
            backend_cfg: self.config.clone(),
            callback: Some(callback),
            running: Arc::new(AtomicBool::new(false)),
            frames_processed: Arc::clone(&self.frames_counter),
            thread: None,
        }))
    }

    fn input_latency_frames(&self) -> u32 {
        64
    }

    fn output_latency_frames(&self) -> u32 {
        64
    }

    fn transport_position(&self) -> Option<u64> {
        Some(self.frames_counter.load(Ordering::Relaxed))
    }
}

struct VirtualStream {
    stream_cfg: StreamConfig,
    backend_cfg: VirtualBackendConfig,
    callback: Option<Box<dyn AudioCallback>>,
    running: Arc<AtomicBool>,
    frames_processed: Arc<AtomicU64>,
    thread: Option<JoinHandle<Box<dyn AudioCallback>>>,
}

impl AudioStream for VirtualStream {
    fn start(&mut self) -> Result<()> {
        if self.running.load(Ordering::Acquire) {
            return Ok(());
        }
        let mut cb = self
            .callback
            .take()
            .ok_or_else(|| CoreError::StreamError("stream callback already active".into()))?;
        let running = Arc::clone(&self.running);
        let frames_processed = Arc::clone(&self.frames_processed);
        let scfg = self.stream_cfg.clone();
        let bcfg = self.backend_cfg.clone();

        running.store(true, Ordering::Release);
        let handle = thread::Builder::new()
            .name("rr-virtual-rt".into())
            .spawn(move || {
                run_virtual_loop(&scfg, &bcfg, cb.as_mut(), &running, &frames_processed);
                running.store(false, Ordering::Release);
                cb
            })
            .map_err(|e| CoreError::StreamError(format!("spawn virtual thread failed: {e}")))?;
        self.thread = Some(handle);
        Ok(())
    }

    fn stop(&mut self) -> Result<()> {
        self.running.store(false, Ordering::Release);
        if let Some(handle) = self.thread.take() {
            match handle.join() {
                Ok(cb) => self.callback = Some(cb),
                Err(_) => return Err(CoreError::StreamError("virtual thread panicked".into())),
            }
        }
        Ok(())
    }

    fn is_running(&self) -> bool {
        self.running.load(Ordering::Acquire)
    }

    fn frames_processed(&self) -> u64 {
        self.frames_processed.load(Ordering::Relaxed)
    }
}

impl Drop for VirtualStream {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

fn run_virtual_loop(
    scfg: &StreamConfig,
    bcfg: &VirtualBackendConfig,
    cb: &mut dyn AudioCallback,
    running: &AtomicBool,
    frames_processed: &AtomicU64,
) {
    let in_ch = scfg.input_channels;
    let out_ch = scfg.output_channels;
    let frames = scfg.buffer_frames;
    let sr = scfg.sample_rate as f64;

    let mut gens = Vec::with_capacity(in_ch);
    for ch in 0..in_ch {
        let sig = bcfg
            .channel_overrides
            .iter()
            .find(|(idx, _)| *idx == ch)
            .map(|(_, s)| *s)
            .unwrap_or(bcfg.default_signal);
        gens.push(ChannelGenerator::new(sig, scfg.sample_rate));
    }

    let mut input_buf = vec![0.0_f32; frames * in_ch];
    let mut output_buf = vec![0.0_f32; frames * out_ch];
    let period = Duration::from_secs_f64(frames as f64 / sr);
    let mut next_tick = Instant::now();
    let mut cb_idx = 0u64;

    while running.load(Ordering::Acquire) {
        if let Some(max_cb) = bcfg.max_callbacks {
            if cb_idx >= max_cb {
                break;
            }
        }

        let stuck = matches!(
            bcfg.fault_mode,
            VirtualFaultMode::StuckDma { from_callback } if cb_idx >= from_callback && cb_idx > 0
        );
        if !stuck {
            for f in 0..frames {
                let base = f * in_ch;
                for (c, gen) in gens.iter_mut().enumerate() {
                    input_buf[base + c] = gen.next_sample(sr);
                }
            }
        }

        if bcfg.pacing == VirtualPacing::RealTime && cb_idx > 0 {
            next_tick += period;
            let now = Instant::now();
            if next_tick > now {
                thread::sleep(next_tick - now);
            } else {
                next_tick = now;
            }
        }

        match &bcfg.fault_mode {
            VirtualFaultMode::JitterSpikesUs { spikes } => {
                if let Some(&(_, delay_us)) = spikes.iter().find(|(i, _)| *i == cb_idx) {
                    thread::sleep(Duration::from_micros(delay_us));
                    next_tick = Instant::now();
                }
            }
            VirtualFaultMode::CallbackStall {
                at_callback,
                stall_ms,
            } if *at_callback == cb_idx => {
                thread::sleep(Duration::from_millis(*stall_ms));
                next_tick = Instant::now();
            }
            _ => {}
        }

        output_buf.fill(0.0);
        cb.process(&input_buf, &mut output_buf, frames);
        frames_processed.fetch_add(frames as u64, Ordering::Relaxed);
        cb_idx += 1;
    }
}
