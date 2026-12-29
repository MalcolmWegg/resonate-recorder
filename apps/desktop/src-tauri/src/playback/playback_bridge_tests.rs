use super::*;
use crate::playback::playback_bridge::worker::fold_to_mono;
use crate::playback::playback_bridge::worker::mix_and_resample;
use rr_bwf::TrackFunction;

#[test]
fn a_take_plays_on_out_1_and_2_only() {
    let out = mix_and_resample(&[0.5, 0.25], 2, 48_000, 8, 48_000, None);
    assert_eq!(out[..2], [0.5, 0.25]);
    assert_eq!(out[2..], [0.0; 6], "OUT 3-8 carry mix, IFB and LTC");
    let mono = mix_and_resample(&[0.5, 0.25], 2, 48_000, 1, 48_000, None);
    assert_eq!(mono, [0.375], "both sides on a one-channel output");
}

#[test]
fn other_tracks_never_creep_into_the_mix() {
    // Every quiet moment and zero crossing of the mix used to let the lavs through.
    let src = [0.2, 0.2, 0.9, 0.9, 0.0, 0.0, 0.9, 0.9];
    let out = mix_and_resample(&src, 4, 48_000, 2, 48_000, None);
    assert_eq!(out, [0.2, 0.2, 0.0, 0.0]);
}

#[test]
fn a_take_without_a_mix_plays_all_its_tracks() {
    let mut raw = [0.3, 0.0, 0.6, 0.0, 0.9, 0.0];
    assert_eq!(fold_to_mono(&mut raw, 3), 2);
    assert!((raw[0] - 0.3).abs() < 1e-6 && (raw[1] - 0.3).abs() < 1e-6);
}

#[test]
fn a_take_nobody_can_stop_any_more_stops_by_itself() {
    let (tx, rx) = mpsc::channel::<()>();
    drop(tx); // PLAY gave up waiting after 3 s
    let worker = std::thread::spawn(move || play_until_stopped(&rx, &AtomicBool::new(false)));
    std::thread::sleep(Duration::from_millis(300));
    assert!(worker.is_finished());
}

#[test]
fn a_take_that_starts_after_stop_or_rec_is_silenced() {
    let mut p = AudioPlaybackEngine::new();
    let started = |stop_tx| StartedTake {
        status: PlaybackStatusDto {
            playing: true,
            file_path: None,
            offset_secs: 0.0,
            duration_secs: 1.0,
            message: "Playing on X".into(),
        },
        stop_tx,
    };
    let turn = p.next_turn();
    p.stop_playback();
    let (tx, rx) = mpsc::channel();
    assert!(!p.install(turn, started(tx)).playing);
    assert_eq!(rx.try_recv(), Err(mpsc::TryRecvError::Disconnected));

    let turn = p.next_turn();
    let (tx, rx) = mpsc::channel();
    assert!(p.install(turn, started(tx)).playing);
    assert_eq!(rx.try_recv(), Err(mpsc::TryRecvError::Empty));
}

/// A take of one second at 24 kHz: 0.25 on the first channel, 0.5 on the second.
fn a_file(name: &str) -> std::path::PathBuf {
    use rr_bwf::{BwfWriter, SampleFormat, TrackInfo, WavFormat, WriterConfig};
    let path = std::env::temp_dir().join(format!("{name}-{}.wav", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let format = WavFormat::new(2, 24_000, SampleFormat::Pcm24).expect("format");
    let track = |n: u16| TrackInfo {
        channel_index: n,
        interleave_index: n,
        name: format!("Mic {n}"),
        function: TrackFunction::Iso,
    };
    let ixml = rr_bwf::IxmlMetadata {
        tracks: vec![track(1), track(2)],
        ..Default::default()
    };
    let cfg = WriterConfig::new(format, rr_bwf::BextChunk::default(), ixml);
    let mut w = BwfWriter::create(&path, cfg).expect("create");
    w.write_interleaved_f32(&[0.25, 0.5].repeat(24_000))
        .expect("write");
    w.finalize().expect("finish");
    path
}

#[test]
fn a_take_goes_out_with_each_track_on_its_own_output_until_stop() {
    let shared = Mutex::new(DesktopEngine::with_folders(None, None));
    let mix = {
        let mut g = shared.lock().expect("engine");
        g.audio_out.play_to = PlayTo {
            takes: TakesTo::Tracks,
            first_track: 9,
            ..PlayTo::default()
        };
        for (at, input) in [(0, 0), (1, 2)] {
            g.state.tracks[at].role = "ISO".into();
            g.state.tracks[at].input_source = Some(input);
        }
        Arc::clone(&g.audio_out.play)
    };
    let path = a_file("rr-to-console");
    let file = path.to_string_lossy();
    let why = play_take(&shared, &file, 0.0, None).expect_err("HW OUT is off");
    assert!(why.contains("HW OUT is off"), "{why}");
    {
        let g = shared.lock().expect("engine");
        let mut m = g.audio_out.mixer.lock().expect("mixer");
        m.state.enabled = true;
        (m.state.output_channels, m.state.sample_rate) = (12, 48_000);
    }
    let status = play_take(&shared, &file, 0.5, None).expect("plays");
    assert_eq!(
        status.message,
        "Playing on 2 tracks, each on its own output"
    );
    let block = || {
        std::thread::sleep(Duration::from_millis(5));
        let mut out = vec![0.0_f32; 12 * 480];
        mix.lock().expect("mix").add_to(&mut out, 12, 48_000);
        out
    };
    let (mut heard, mut last) = (0, vec![]);
    // The drive may be slow: go on until all of it has come.
    for _ in 0..1000 {
        let out = block();
        let n = out.chunks(12).filter(|f| f[8] > 0.2).count();
        if n == 480 {
            last = out[12 * 479..].to_vec();
        }
        heard += n;
        if heard > 23_500 && n == 0 {
            break;
        }
    }
    assert!(
        (23_500..24_100).contains(&heard),
        "half a second at 48 kHz: {heard}"
    );
    assert!((last[8] - 0.25).abs() < 1e-3 && (last[10] - 0.5).abs() < 1e-3);
    let rest: f32 = last
        .iter()
        .enumerate()
        .filter(|(n, _)| ![8, 10].contains(n))
        .map(|(_, s)| s)
        .sum();
    assert!(rest.abs() < 1e-9, "nothing on the others");

    play_take(&shared, &file, 0.0, None).expect("again");
    assert!((0..1000).any(|_| block().iter().any(|s| *s > 0.1)));
    shared.lock().expect("engine").stop_playback();
    std::thread::sleep(Duration::from_millis(150));
    block();
    assert!(block().iter().all(|s| *s == 0.0), "silent after STOP");
    #[cfg(target_os = "linux")]
    {
        std::thread::sleep(Duration::from_millis(300));
        let open = std::fs::read_dir("/proc/self/fd").expect("fd");
        let open = open.filter_map(|f| std::fs::read_link(f.ok()?.path()).ok());
        assert_eq!(open.filter(|f| *f == path).count(), 0, "the file is open");
    }
    let _ = std::fs::remove_file(path);
}

#[test]
fn a_missing_output_is_never_replaced_by_the_system_default() {
    assert!(resolve_output_device("no such output").is_err());
}

#[test]
fn mix_and_resample_handles_iso_solo_and_rate_conversion() {
    let mut src = Vec::new();
    for n in 0..480 {
        let s = (n as f32 / 480.0) * 0.5;
        src.extend_from_slice(&[0.0, 0.0, s, -s]);
    }
    let iso = mix_and_resample(&src, 4, 48_000, 2, 48_000, Some(2));
    assert_eq!(iso.len(), 480 * 2);
    assert!((iso[200] - iso[201]).abs() < 1e-6);
    assert!(iso[479 * 2] > 0.45);
    let resampled = mix_and_resample(&src, 4, 48_000, 2, 44_100, Some(2));
    assert_eq!(resampled.len(), 441 * 2);
}
