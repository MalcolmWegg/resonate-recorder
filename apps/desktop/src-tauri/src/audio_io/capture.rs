//! Real-time capture: `cpal` callback -> lock-free SPSC ring -> capture worker thread.
//! The callback never allocates or locks; the worker feeds the pre-roll/LTC ring, the disk
//! sink, Always-Record and the bus monitor.

use super::device_gap::DeviceGap;
use super::*;

/// WASAPI keeps only about 20 ms by default and silently discards audio when the computer
/// stalls longer than that. A larger buffer costs nothing: packets still arrive every 10 ms.
const WASAPI_BUFFER_SECS: f64 = 0.5;

/// Real-time capture state owned by the `cpal` callback closure.
struct RtCapture {
    producer: rtrb::Producer<f32>,
    scratch: Vec<f32>,
    tap: Arc<LiveMeterTap>,
    health: Arc<CaptureHealth>,
    channels: usize,
    sample_rate: u32,
    /// Windows only: spots audio lost before it reached us.
    gap: Option<DeviceGap>,
    /// When the first packet was captured (WASAPI) or this stream was set up (ASIO).
    first_packet: Option<cpal::StreamInstant>,
    /// ASIO drivers' own time stamps are unreliable, so use the time each buffer arrives.
    arrival_clock: Option<std::time::Instant>,
}

impl RtCapture {
    fn check_gap(&mut self, samples: usize, captured: cpal::StreamInstant) {
        let ch = self.channels.max(1);
        let Some(gap) = self.gap.as_mut() else {
            return;
        };
        let at = match self.arrival_clock {
            Some(start) => start.elapsed(),
            None => captured
                .duration_since(self.first_packet.get_or_insert(captured))
                .unwrap_or_default(),
        };
        let lost = gap.packet(at.as_secs_f64(), samples / ch, self.sample_rate);
        if lost > 0 {
            self.health
                .dropped_samples
                .fetch_add(lost * ch as u64, Ordering::Relaxed);
        }
    }

    #[inline]
    fn process<T: Copy>(&mut self, data: &[T], conv: fn(T) -> f32) {
        let ch = self.channels.max(1);
        let frames = data.len() / ch;
        self.health.timing.on_callback(frames, self.sample_rate);
        self.health
            .frames_captured
            .fetch_add(frames as u64, Ordering::Relaxed);
        self.health
            .last_buffer_frames
            .store(frames as u32, Ordering::Relaxed);
        if self.scratch.len() < data.len() {
            // Only if the driver delivers a larger buffer than pre-allocated (rare).
            self.scratch.resize(data.len(), 0.0);
        }
        let n = data.len() - data.len() % ch;
        let buf = &mut self.scratch[..n];
        for (d, &s) in buf.iter_mut().zip(data.iter()) {
            let v = conv(s);
            *d = if v.is_finite() { v } else { 0.0 };
        }
        self.tap.push_interleaved_f32(buf, ch);
        let free = self.producer.slots();
        let fit = n.min(free - free % ch);
        if fit < n {
            self.health
                .dropped_samples
                .fetch_add((n - fit) as u64, Ordering::Relaxed);
        }
        if fit > 0 {
            let _ = self.producer.push_entire_slice(&buf[..fit]);
        }
    }
}

fn build_capture_stream<T>(
    dev: &cpal::Device,
    cfg: &cpal::StreamConfig,
    mut rt: RtCapture,
    conv: fn(T) -> f32,
    health: Arc<CaptureHealth>,
) -> Result<cpal::Stream, cpal::BuildStreamError>
where
    T: cpal::SizedSample + Copy + Send + 'static,
{
    dev.build_input_stream(
        cfg,
        move |data: &[T], info: &cpal::InputCallbackInfo| {
            rt.check_gap(data.len(), info.timestamp().capture);
            rt.process(data, conv);
        },
        move |err| {
            eprintln!("resonate-desktop audio input error: {err}");
            health.report_stream_error(err.to_string());
        },
        None,
    )
}

fn conv_f32(s: f32) -> f32 {
    s
}
fn conv_i16(s: i16) -> f32 {
    f32::from(s) / 32_768.0
}
fn conv_u16(s: u16) -> f32 {
    (f32::from(s) - 32_768.0) / 32_768.0
}
fn conv_i32(s: i32) -> f32 {
    (f64::from(s) / 2_147_483_648.0) as f32
}
fn conv_u32(s: u32) -> f32 {
    ((f64::from(s) - 2_147_483_648.0) / 2_147_483_648.0) as f32
}
fn conv_f64(s: f64) -> f32 {
    s as f32
}

/// Choose a capture config at `desired_sr` if the device supports it, else the default.
fn pick_input_config(
    dev: &cpal::Device,
    desired_sr: u32,
) -> Result<(cpal::SupportedStreamConfig, Option<String>), String> {
    let default = dev
        .default_input_config()
        .map_err(|e| format!("Default input config error: {e}"))?;
    if default.sample_rate().0 == desired_sr {
        return Ok((default, None));
    }
    if let Ok(ranges) = dev.supported_input_configs() {
        let default_fmt = default.sample_format();
        let best = ranges
            .filter(|r| r.min_sample_rate().0 <= desired_sr && desired_sr <= r.max_sample_rate().0)
            // Prefer the device's own channel count (what the device list reports). Sound-server
            // plugins (PulseAudio/PipeWire "pulse"/"default") accept up to 32 channels and would
            // otherwise upmix a stereo source onto fake extra inputs.
            .max_by_key(|r| {
                (
                    r.channels() == default.channels(),
                    r.sample_format() == default_fmt,
                    r.channels(),
                )
            });
        if let Some(r) = best {
            return Ok((r.with_sample_rate(cpal::SampleRate(desired_sr)), None));
        }
    }
    let actual = default.sample_rate().0;
    Ok((
        default,
        Some(format!(
            "device does not offer {desired_sr} Hz, running at {actual} Hz"
        )),
    ))
}

/// Open a capture stream (blocking up to 3 s). Must NOT be called with the engine lock held.
pub fn open_capture(req: OpenRequest) -> Result<OpenedStream, String> {
    let (ready_tx, ready_rx) = mpsc::channel::<Result<(usize, u32, Option<String>), String>>();
    let (stop_tx, stop_rx) = mpsc::channel::<()>();
    let (cmd_tx, cmd_rx) = mpsc::channel::<WorkerCmd>();
    let OpenRequest {
        input_id,
        output_id,
        desired_sample_rate,
        tap,
        live_dsp,
        health,
        ar_sink,
        bus_slot,
    } = req;
    let target_id = input_id.clone();

    std::thread::spawn(move || {
        let dev = match find_device(&target_id, true) {
            Ok(d) => d,
            Err(e) => {
                let _ = ready_tx.send(Err(format!("Input: {e}")));
                return;
            }
        };
        let wasapi = cfg!(windows) && !dev.is_asio;
        let (cfg, warning) = match pick_input_config(&dev, desired_sample_rate) {
            Ok(v) => v,
            Err(e) => {
                let _ = ready_tx.send(Err(e));
                return;
            }
        };
        let ch = (cfg.channels() as usize).max(1);
        let sr = cfg.sample_rate().0;
        live_dsp.configure_stream(ch, sr);
        tap.reset();
        let (producer, consumer) =
            rtrb::RingBuffer::<f32>::new(ch * sr as usize * CAPTURE_RING_SECS);
        let rt = RtCapture {
            producer,
            scratch: vec![0.0; ch * 16_384],
            tap: Arc::clone(&tap),
            health: Arc::clone(&health),
            channels: ch,
            sample_rate: sr,
            gap: cfg!(windows).then(Default::default),
            first_packet: None,
            arrival_clock: dev.is_asio.then(std::time::Instant::now),
        };
        let mut stream_cfg: cpal::StreamConfig = cfg.clone().into();
        if wasapi {
            let frames = (f64::from(sr) * WASAPI_BUFFER_SECS) as u32;
            stream_cfg.buffer_size = cpal::BufferSize::Fixed(frames);
        }
        let h = Arc::clone(&health);
        let stream_res = match cfg.sample_format() {
            cpal::SampleFormat::F32 => build_capture_stream(&dev, &stream_cfg, rt, conv_f32, h),
            cpal::SampleFormat::I16 => build_capture_stream(&dev, &stream_cfg, rt, conv_i16, h),
            cpal::SampleFormat::U16 => build_capture_stream(&dev, &stream_cfg, rt, conv_u16, h),
            cpal::SampleFormat::I32 => build_capture_stream(&dev, &stream_cfg, rt, conv_i32, h),
            cpal::SampleFormat::U32 => build_capture_stream(&dev, &stream_cfg, rt, conv_u32, h),
            cpal::SampleFormat::F64 => build_capture_stream(&dev, &stream_cfg, rt, conv_f64, h),
            other => {
                let _ = ready_tx.send(Err(format!("Unsupported sample format: {other:?}")));
                return;
            }
        };
        let stream = match stream_res {
            Ok(s) => s,
            Err(e) => {
                let _ = ready_tx.send(Err(format!("Failed to open audio stream: {e}")));
                return;
            }
        };
        let worker_dsp = Arc::clone(&live_dsp);
        let worker_health = Arc::clone(&health);
        let worker = std::thread::spawn(move || {
            run_capture_worker(
                consumer,
                ch,
                sr,
                worker_dsp,
                ar_sink,
                bus_slot,
                worker_health,
                cmd_rx,
            )
        });
        if let Err(e) = stream.play() {
            let _ = ready_tx.send(Err(format!("Failed to start audio stream: {e}")));
            return;
        }
        if ready_tx.send(Ok((ch, sr, warning))).is_err() {
            // Caller timed out and gave up; close immediately.
            return;
        }
        let _ = stop_rx.recv();
        drop(stream);
        let _ = worker.join();
    });

    match ready_rx.recv_timeout(OPEN_TIMEOUT) {
        Ok(Ok((channels, sample_rate, warning))) => Ok(OpenedStream {
            input_id,
            output_id,
            channels,
            sample_rate,
            warning,
            stop_tx,
            cmd_tx,
        }),
        Ok(Err(msg)) => Err(msg),
        Err(_) => Err("Timed out opening audio input stream".to_owned()),
    }
}

/// Pull every whole frame currently in the ring into `block`. Returns frames moved.
fn drain_ring(cons: &mut rtrb::Consumer<f32>, ch: usize, block: &mut Vec<f32>) -> usize {
    let avail = cons.slots();
    let n = avail - avail % ch;
    block.clear();
    if n == 0 {
        return 0;
    }
    if let Ok(chunk) = cons.read_chunk(n) {
        let (a, b) = chunk.as_slices();
        block.extend_from_slice(a);
        block.extend_from_slice(b);
        chunk.commit_all();
    }
    block.len() / ch
}

struct WorkerSinks {
    record_tx: Option<SyncSender<Vec<f32>>>,
    ar_sink: RecordSinkSlot,
    bus_slot: BusMonitorSlot,
    health: Arc<CaptureHealth>,
}

impl WorkerSinks {
    fn process(&mut self, live_dsp: &LiveDspTap, block: &[f32], ch: usize, sr: u32) {
        if block.is_empty() {
            return;
        }
        let start_abs = live_dsp.abs_frames();
        live_dsp.push_block(block);
        if let Some(tx) = self.record_tx.as_ref() {
            // Blocking: back-pressure lands in the capture ring where overflow is counted.
            if tx.send(block.to_vec()).is_err() {
                self.record_tx = None;
                self.health.record_sink_lost.store(true, Ordering::Relaxed);
            }
        }
        if let Ok(g) = self.ar_sink.lock() {
            if let Some(tx) = g.as_ref() {
                // Non-blocking: a full queue drops this block; the writer sees the gap via
                // `abs_frame` and starts a new segment with the correct TimeReference.
                let _ = tx.try_send(ArChunk {
                    abs_frame: start_abs,
                    samples: block.to_vec(),
                });
            }
        }
        if let Ok(g) = self.bus_slot.lock() {
            if let Some(tx) = g.as_ref() {
                if !tx.is_full() {
                    let _ = tx.try_send((block.to_vec(), ch, sr));
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run_capture_worker(
    mut cons: rtrb::Consumer<f32>,
    ch: usize,
    sample_rate: u32,
    live_dsp: Arc<LiveDspTap>,
    ar_sink: RecordSinkSlot,
    bus_slot: BusMonitorSlot,
    health: Arc<CaptureHealth>,
    cmd_rx: Receiver<WorkerCmd>,
) {
    let mut block: Vec<f32> = Vec::with_capacity(ch * 8192);
    let mut sinks = WorkerSinks {
        record_tx: None,
        ar_sink,
        bus_slot,
        health,
    };
    loop {
        let moved = drain_ring(&mut cons, ch, &mut block);
        if moved > 0 {
            sinks.process(&live_dsp, &block, ch, sample_rate);
        }
        while let Ok(cmd) = cmd_rx.try_recv() {
            match cmd {
                WorkerCmd::AttachRecord {
                    tx,
                    preroll_secs,
                    reply,
                } => {
                    let (pre, _, _) = live_dsp.snapshot_last_secs(preroll_secs);
                    let preroll_frames = (pre.len() / ch) as u64;
                    let now_abs = live_dsp.abs_frames();
                    let mut ok = true;
                    for chunk in pre.chunks(ch * PREROLL_CHUNK_FRAMES) {
                        if tx.send(chunk.to_vec()).is_err() {
                            ok = false;
                            break;
                        }
                    }
                    if ok {
                        sinks.record_tx = Some(tx);
                    }
                    let _ = reply.send(RecordAttachInfo {
                        preroll_frames,
                        start_abs_frame: now_abs.saturating_sub(preroll_frames),
                        now_abs_frame: now_abs,
                        sample_rate,
                        ltc_anchor: live_dsp.ltc_snapshot().anchor,
                    });
                }
                WorkerCmd::DetachRecord { reply } => {
                    // Flush everything already captured into the take before detaching.
                    if drain_ring(&mut cons, ch, &mut block) > 0 {
                        sinks.process(&live_dsp, &block, ch, sample_rate);
                    }
                    sinks.record_tx = None;
                    let _ = reply.send(());
                }
            }
        }
        if moved == 0 {
            if cons.is_abandoned() && cons.slots() < ch {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn worker_fixture(
        ch: usize,
    ) -> (
        rtrb::Producer<f32>,
        Sender<WorkerCmd>,
        Arc<LiveDspTap>,
        std::thread::JoinHandle<()>,
    ) {
        let (prod, cons) = rtrb::RingBuffer::<f32>::new(ch * 48_000);
        let dsp = Arc::new(LiveDspTap::new(None));
        dsp.configure_stream(ch, 48_000);
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let d = Arc::clone(&dsp);
        let h = std::thread::spawn(move || {
            run_capture_worker(
                cons,
                ch,
                48_000,
                d,
                Arc::new(Mutex::new(None)),
                Arc::new(Mutex::new(None)),
                Arc::new(CaptureHealth::default()),
                cmd_rx,
            )
        });
        (prod, cmd_tx, dsp, h)
    }

    /// Pre-roll + live audio must arrive as one contiguous, frame-aligned stream for
    /// channel counts that do not divide the chunk size (regression: channel rotation).
    #[test]
    fn preroll_handoff_is_contiguous_and_frame_aligned_for_odd_channel_counts() {
        for ch in [1usize, 2, 6, 10, 12] {
            let (mut prod, cmd_tx, dsp, h) = worker_fixture(ch);
            // Sample value encodes (frame index * 100 + channel) so misalignment is detectable.
            let mut frame_idx = 0u64;
            let mut push_frames = |prod: &mut rtrb::Producer<f32>, n: usize| {
                let mut v = Vec::with_capacity(n * ch);
                for _ in 0..n {
                    for c in 0..ch {
                        v.push((frame_idx * 100 + c as u64) as f32);
                    }
                    frame_idx += 1;
                }
                while prod.push_entire_slice(&v).is_err() {
                    std::thread::sleep(Duration::from_millis(1));
                }
            };
            for _ in 0..30 {
                push_frames(&mut prod, 1000);
            }
            while dsp.abs_frames() < 30_000 {
                std::thread::sleep(Duration::from_millis(1));
            }
            let (tx, rx) = mpsc::sync_channel::<Vec<f32>>(1024);
            let (reply, reply_rx) = mpsc::channel();
            cmd_tx
                .send(WorkerCmd::AttachRecord {
                    tx,
                    preroll_secs: 1,
                    reply,
                })
                .expect("attach");
            let info = reply_rx.recv().expect("reply");
            assert_eq!(info.preroll_frames, 30_000);
            assert_eq!(info.start_abs_frame, 0);
            for _ in 0..7 {
                push_frames(&mut prod, 777);
            }
            let (dreply, dreply_rx) = mpsc::channel();
            // Let the worker drain what we pushed, then detach.
            std::thread::sleep(Duration::from_millis(50));
            cmd_tx
                .send(WorkerCmd::DetachRecord { reply: dreply })
                .expect("detach");
            dreply_rx.recv().expect("detached");
            let got: Vec<f32> = rx.try_iter().flatten().collect();
            assert_eq!(got.len() % ch, 0, "ch={ch}");
            assert_eq!(got.len() / ch, 30_000 + 7 * 777, "ch={ch}");
            for (i, frame) in got.chunks_exact(ch).enumerate() {
                for (c, &s) in frame.iter().enumerate() {
                    assert_eq!(s, (i as u64 * 100 + c as u64) as f32, "ch={ch} frame={i}");
                }
            }
            drop(prod);
            drop(cmd_tx);
            let _ = h.join();
        }
    }
}
