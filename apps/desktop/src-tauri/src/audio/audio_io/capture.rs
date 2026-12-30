//! Real-time capture: `cpal` callback -> lock-free SPSC ring -> capture worker thread.
//! The callback never allocates or locks; the worker feeds the pre-roll/LTC ring, the disk
//! sink, Always-Record and the bus monitor. Only the bus monitor gets the talkback mic.

mod worker;
use worker::{run_capture_worker, Worker};

mod blocks;
mod sinks;
mod slowest;
#[cfg(test)]
use sinks::Faults;
use sinks::WorkerSinks;

mod callback;
pub(super) use callback::{
    conv_f32, conv_f64, conv_i16, conv_i32, conv_u16, conv_u32, Hole, RtCapture,
};

use super::keep_alive::{keep_alive, start_stream, ToldIfItDies};
use super::open_gate::{open_timeout, opening};
use super::*;
use crate::system::fast_thread;

/// For `per_sec` samples a second. All of its memory is used once, so that it is really there.
fn capture_ring(per_sec: usize) -> (rtrb::Producer<f32>, rtrb::Consumer<f32>) {
    let secs = CAPTURE_RING_SAMPLES / per_sec.max(1);
    let samples = per_sec * secs.clamp(*CAPTURE_RING_SECS.start(), *CAPTURE_RING_SECS.end());
    let (mut to, mut from) = rtrb::RingBuffer::new(samples);
    if let Ok(all) = to.write_chunk(samples) {
        all.commit_all();
    }
    if let Ok(all) = from.read_chunk(samples) {
        all.commit_all();
    }
    (to, from)
}

/// Open a capture stream (blocks for up to [`open_timeout`]). Must NOT be called with the engine lock held.
pub fn open_capture(req: OpenRequest) -> Result<OpenedStream, String> {
    let (opener, waiting) = opening::<(usize, u32, Option<String>)>();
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
        talkback,
    } = req;
    let target_id = input_id.clone();
    let both_ways = output_id.trim_start_matches("out:") == input_id;
    #[cfg(all(windows, feature = "asio"))]
    super::asio::prepare(&target_id);

    fast_thread::spawn("rr-capture", move || {
        let _told = ToldIfItDies(Arc::clone(&health));
        let need = Need {
            rate: Some(desired_sample_rate),
            both: both_ways,
        };
        let dev = match find_device(&target_id, true, need) {
            Ok(d) => d,
            Err(e) => {
                opener.answer(Err(format!("Input: {e}")));
                return;
            }
        };
        let (cfg, warning) = match pick_config(&dev, true, desired_sample_rate) {
            Ok(v) => v,
            Err(e) => {
                opener.answer(Err(e));
                return;
            }
        };
        let ch = (cfg.channels() as usize).max(1);
        let sr = cfg.sample_rate().0;
        let in_time = opener.in_time(|| {
            live_dsp.configure_stream(ch, sr);
            tap.reset();
        });
        if in_time.is_none() {
            return;
        }
        let (producer, consumer) = capture_ring(ch * sr as usize);
        let (holes, hole_rx) = rtrb::RingBuffer::<Hole>::new(1024);
        let in_use = Arc::new(AtomicBool::new(false));
        let rings = (producer, holes);
        let mut rt = RtCapture::new(rings, (ch, sr), &tap, &health, dev.is_asio());
        rt.in_use = Arc::clone(&in_use);
        let (back_tx, back_rx) = mpsc::channel();
        let stream = match start_stream(&dev, &cfg, rt, &health, &back_tx) {
            Ok(s) => s,
            Err(e) => {
                opener.answer(Err(e));
                return;
            }
        };
        let worker_dsp = Arc::clone(&live_dsp);
        let worker_health = Arc::clone(&health);
        let worker = opener.in_time(|| {
            let sinks = WorkerSinks::new((ch, sr), ar_sink, bus_slot, worker_health, talkback);
            let worker = Worker::new(consumer, hole_rx, (ch, sr), worker_dsp, sinks);
            let started = fast_thread::spawn("rr-sound", move || {
                fast_thread::for_disk();
                run_capture_worker(worker, cmd_rx)
            });
            match started {
                Ok(worker) => {
                    in_use.store(true, Ordering::Release);
                    opener.answer(Ok((ch, sr, warning)));
                    Some(worker)
                }
                Err(e) => {
                    opener.answer(Err(e));
                    None
                }
            }
        });
        // Too late, or nobody to take the sound: close it again.
        let Some(worker) = worker.flatten() else {
            return;
        };
        keep_alive(
            (stream, dev),
            (&target_id, need),
            (ch, sr),
            &health,
            (back_tx, back_rx),
            &worker,
            &stop_rx,
        );
        let _ = worker.join();
    })?;

    let (channels, sample_rate, warning) = waiting.wait(
        open_timeout(&input_id),
        "Timed out opening audio input stream",
    )?;
    Ok(OpenedStream {
        input_id,
        output_id,
        channels,
        sample_rate,
        warning,
        stop_tx,
        cmd_tx,
    })
}

#[cfg(test)]
#[path = "capture_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "capture_fault_tests.rs"]
mod fault_tests;
