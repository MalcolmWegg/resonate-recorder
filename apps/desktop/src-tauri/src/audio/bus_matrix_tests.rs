//! Unit tests for the output bus mixer (`bus_matrix`).

use super::*;
use rr_timecode::LtcDecoder;

/// More than one test block plus the reserve the output keeps before it starts playing.
const ENOUGH: usize = 600;

/// `ENOUGH` frames of constant `(l, r)`, arriving in small blocks as from a sound card.
fn arrive(m: &mut OutputBusMixer, l: f32, r: f32) {
    for _ in 0..ENOUGH / 60 {
        m.push_live_input(&stereo_block(60, l, r), 2);
    }
}

/// Interleaved stereo block with `frames` frames of constant `(l, r)`.
fn stereo_block(frames: usize, l: f32, r: f32) -> Vec<f32> {
    (0..frames).flat_map(|_| [l, r]).collect()
}

/// What the bus meters are handed (linear).
fn bus_peaks(m: &mut OutputBusMixer) -> [f32; OUTPUT_BUS_COUNT] {
    let mut levels = MixLevels::default();
    m.take_levels(&mut levels);
    levels.buses
}

#[test]
fn routes_live_multiframe_input_to_mix_ifb1_ifb2_and_hp() {
    let mut m = OutputBusMixer::new(16);
    m.state.enabled = true;
    m.set_track_input_source(2, Some(0)); // HW IN 1 -> Track 3 (Boom 1, sends MIX + IFB2)
    arrive(&mut m, 0.5, 0.0);
    let mut out = vec![0.0f32; 4 * 8];
    m.render_live_block(&mut out, 8, 48_000);
    // Bus 5 (IFB 2) -> physical ch 6 (index 5), Bus 0 (HP L) -> ch 1 (index 0)
    assert!(
        out[5].abs() > 0.1,
        "IFB 2 output must carry routed live audio"
    );
    assert!(out[0].abs() > 0.1, "HP L output must carry live Mix L");
    assert!(
        bus_peaks(&mut m)[5] > 0.1,
        "IFB 2 meter must reflect live peak"
    );
}

#[test]
fn stereo_input_feeding_tracks_1_2_3_reaches_hp_mix_and_both_ifbs() {
    let mut m = OutputBusMixer::new(16);
    m.state.enabled = true;
    // Typical 2ch USB interface: Track 1 <- IN 1, Track 2 <- IN 2, Track 3 <- IN 1.
    m.set_track_input_source(2, Some(0));
    let frames = 64;
    arrive(&mut m, 0.4, 0.4);
    let mut out = vec![0.0f32; frames * 8];
    m.render_live_block(&mut out, 8, 48_000);
    let last = (frames - 1) * 8;
    let peaks = bus_peaks(&mut m);
    for (ch, label) in [
        (0, "HP L"),
        (1, "HP R"),
        (2, "MIX L"),
        (3, "MIX R"),
        (4, "IFB 1"),
        (5, "IFB 2"),
    ] {
        assert!(
            out[last + ch].abs() > 0.1,
            "{label} must carry live stereo input"
        );
        assert!(peaks[ch] > 0.1, "{label} meter must move");
    }
    assert!(
        m.live_frames_buffered() <= ENOUGH - frames,
        "input is used up"
    );
}

#[test]
fn unpatched_track_is_silent_on_every_bus() {
    let mut m = OutputBusMixer::new(16);
    m.state.enabled = true;
    // Only Track 1 would receive the 2ch input by default; unpatch Tracks 1 & 2.
    m.set_track_input_source(0, None);
    m.set_track_input_source(1, None);
    assert_eq!(m.track_input_source(0), None);
    arrive(&mut m, 0.6, 0.6);
    let mut out = vec![0.0f32; 32 * 8];
    m.render_live_block(&mut out, 8, 48_000);
    assert!(
        out.iter().all(|&s| s == 0.0),
        "unpatched tracks must route no input"
    );

    // Re-patching restores the feed.
    m.set_track_input_source(0, Some(0));
    arrive(&mut m, 0.6, 0.6);
    m.render_live_block(&mut out, 8, 48_000);
    assert!(
        out[31 * 8 + 2].abs() > 0.1,
        "re-patched Track 1 feeds MIX L"
    );
}

#[test]
fn partial_frames_never_misalign_channels() {
    let mut m = OutputBusMixer::new(16);
    m.state.enabled = true;
    // Track 1 <- IN 1 only (pan hard L); unpatch Track 2 so only IN 1 is audible.
    m.set_track_input_source(1, None);
    // A trailing half-frame must be dropped, not shift IN 2 samples into IN 1.
    m.push_live_input(&[0.5, 0.0, 0.5, 0.0, 0.5], 2);
    m.push_live_input(&[0.5, 0.0], 2);
    assert_eq!(m.live_frames_buffered(), 3);
    arrive(&mut m, 0.5, 0.0);
    let mut out = vec![0.0f32; 3 * 8];
    m.render_live_block(&mut out, 8, 48_000);
    for f in 0..3 {
        assert!(out[f * 8 + 2] > 0.3, "frame {f}: MIX L keeps IN 1 aligned");
    }
}

#[test]
fn hw_out_disabled_stays_silent_even_with_live_input() {
    let mut m = OutputBusMixer::new(16);
    m.push_live_input(&stereo_block(16, 0.5, 0.5), 2);
    let mut out = vec![0.3f32; 16 * 8];
    m.render_live_block(&mut out, 8, 48_000);
    assert!(out.iter().all(|&s| s == 0.0));
    assert_eq!(bus_peaks(&mut m), [0.0; OUTPUT_BUS_COUNT]);
}

#[test]
fn timecode_only_counts_as_sent_on_an_output_the_interface_has() {
    let mut m = OutputBusMixer::new(2);
    m.state.enabled = true;
    m.state.ltc_out_enabled = true;
    m.state.output_channels = 8;
    assert!(m.state.sending_ltc(), "OUT 8 of 8");
    m.state.output_channels = 2;
    assert!(!m.state.sending_ltc(), "there is no OUT 8");
    m.set_bus_route(BUS_LTC, 2);
    assert!(m.state.sending_ltc());
}

#[test]
fn the_bottom_of_the_master_fader_is_off() {
    let mut m = OutputBusMixer::new(16);
    m.state.enabled = true;
    m.apply_options(&OutputBusOptionsPatchDto {
        ltc_out_enabled: None,
        thumper_out_enabled: None,
        slate_on_tracks: None,
        master_mix_db: Some(-60.0),
    });
    arrive(&mut m, 0.9, 0.9);
    let mut out = vec![0.0f32; 64 * 8];
    m.render_live_block(&mut out, 8, 48_000);
    assert!(out.as_chunks::<8>().0.iter().all(|f| f[2] == 0.0));
}

#[test]
fn ltc_out_bus_generates_valid_smpte_frames() {
    let mut mixer = OutputBusMixer::new(2);
    mixer.state.enabled = true;
    mixer.state.ltc_out_enabled = true;

    let mut dec = LtcDecoder::new(48_000, FrameRate::Fps23_976).expect("decoder");
    let mut ltc_samples = Vec::with_capacity(48_000 / 4);
    let mut block = vec![0.0f32; 8 * 256];
    for _ in 0..48 {
        mixer.render_live_block(&mut block, 8, 48_000);
        for f in 0..256 {
            ltc_samples.push(block[f * 8 + 7]);
        }
    }
    let mut decoded = Vec::new();
    dec.process_samples(&ltc_samples, |frame| decoded.push(frame));
    assert!(
        !decoded.is_empty(),
        "LTC OUT bus must decode as valid SMPTE frames"
    );
}

#[test]
fn resamples_44k1_input_to_48k_output_without_fifo_runaway() {
    let mut m = OutputBusMixer::new(16);
    m.state.enabled = true;
    m.configure_sample_rate(48_000);
    m.set_track_input_source(2, Some(0));
    let mut out = vec![0.0f32; 480 * 8];
    let mut tail_ok = true;
    // 4 seconds: input callbacks of 441 frames @ 44.1k vs output blocks of 480 @ 48k (10 ms each).
    for block in 0..400 {
        m.push_live_input_at(&stereo_block(441, 0.4, 0.4), 2, 44_100);
        m.render_live_block(&mut out, 8, 48_000);
        if block > 200 {
            // MIX L (ch index 2) must carry continuous audio once primed.
            tail_ok &= out.as_chunks::<8>().0.iter().all(|f| f[2] > 0.1);
        }
    }
    assert!(tail_ok, "resampled MIX L must be continuous after priming");
    let fill = m.live_frames_buffered() as f64;
    assert!(
        fill < 1_600.0,
        "drift servo keeps the delay short, got {fill} frames"
    );
}
