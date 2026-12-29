use super::*;
use crate::audio::audio_io::health::CallbackTiming;

#[test]
fn rta_ring_sums_masked_channels_in_order() {
    let tap = LiveMeterTap::new(4);
    tap.set_rta_mask(0b0101); // channels 0 and 2
                              // 3 frames x 4 channels; DC blocker passes the first sample of a step unchanged.
    tap.push_interleaved_f32(
        &[0.1, 9.0, 0.2, 9.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
        4,
    );
    let mut out = [1.0_f32; 5];
    tap.snapshot_rta(&mut out);
    assert_eq!(out[0], 0.0, "never-written history reads as silence");
    assert_eq!(out[1], 0.0);
    assert!(
        (out[2] - 0.3).abs() < 1e-6,
        "frame 0 = ch0 + ch2, got {}",
        out[2]
    );
    assert!(
        out[3] < 0.0 && out[4] < 0.0,
        "DC blocker decays after the step"
    );
    tap.reset();
    tap.snapshot_rta(&mut out);
    assert!(out.iter().all(|&v| v == 0.0));
}

#[test]
fn an_input_that_stopped_is_not_called_live() {
    let mut a = LiveAudioSession::new(2);
    (a.live_active, a.active_input_id) = (true, "Line".into());
    a.status_message = "LIVE: Line".into();
    assert_eq!(a.device_status_tuple().3, "LIVE: Line");
    a.health.report_stream_error("unplugged".into());
    let (_, _, live, text) = a.device_status_tuple();
    assert_eq!(
        (live, text.as_str()),
        (false, "NOT RUNNING: Line: unplugged")
    );
    a.health.clear_stream_error();
    assert!(a.device_status_tuple().2, "it came back");
}

#[test]
fn callback_timing_reports_peak_and_p99() {
    let t = CallbackTiming::default();
    assert_eq!(t.snapshot(), (0, 0));
    t.on_callback(480, 48_000);
    std::thread::sleep(Duration::from_millis(30));
    t.on_callback(480, 48_000);
    let (peak, p99) = t.snapshot();
    assert!(peak >= 15_000, "peak {peak}");
    assert_eq!(peak, p99);
    t.reset();
    assert_eq!(t.snapshot(), (0, 0));
}
