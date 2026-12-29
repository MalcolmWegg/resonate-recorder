use super::*;
use crate::audio::audio_output::opening::RtRender;
use std::sync::mpsc;
use std::time::Duration;

fn opened(name: &str, channels: usize, sample_rate: u32) -> Result<OpenOutput, String> {
    let (stop_tx, _) = mpsc::channel();
    Ok(OpenOutput {
        name: name.into(),
        channels,
        sample_rate,
        stop_tx,
    })
}

#[test]
fn the_mixer_runs_at_the_rate_of_the_output_that_is_on() {
    let mut o = LiveAudioOutput::new(16);
    let slow = o.prepare(Some("out:Bluetooth"), 48_000).turn;
    let chosen = o.prepare(Some("out:Dante"), 48_000).turn;
    let on = o
        .install(chosen, opened("Dante", 8, 96_000), Carry::Everything)
        .expect("on");
    assert_eq!((on.sample_rate, on.output_channels), (96_000, 8));
    // The device given up earlier opens after all.
    let after = o
        .install(slow, opened("Bluetooth", 2, 44_100), Carry::Everything)
        .expect("ignored");
    assert_eq!((after.sample_rate, after.output_channels), (96_000, 8));
    assert_eq!(after.selected_device_name, "Dante");
}

#[test]
fn a_one_channel_output_has_no_second_output() {
    let mut o = LiveAudioOutput::new(16);
    let turn = o.prepare(None, 48_000).turn;
    let on = o
        .install(turn, opened("Mono", 1, 48_000), Carry::Everything)
        .expect("on");
    assert_eq!(on.output_channels, 1);
}

#[test]
fn timecode_coming_back_never_undoes_a_newer_choice() {
    let shared = Mutex::new(DesktopEngine::new());
    let turn = shared.lock().expect("engine").audio_out.turn;
    // Nothing is waiting any more: the operator clicked HW OUT or LTC OUT a moment ago.
    assert!(turn_on(&shared, Some("out:gone"), Carry::LtcOnly).is_ok());
    assert_eq!(shared.lock().expect("engine").audio_out.turn, turn);
}

#[test]
fn a_busy_mixer_never_silences_a_block() {
    let mixer = Arc::new(Mutex::new(OutputBusMixer::new(16)));
    if let Ok(mut g) = mixer.lock() {
        // Outputs on, with a slate tone, so every block must carry sound.
        g.state.enabled = true;
        g.state.slate_active = true;
    }
    let mut rt = RtRender {
        mixer: Arc::clone(&mixer),
        play: Arc::default(),
        rx: None,
        channels: 8,
        sample_rate: 48_000,
    };
    let mut silent = 0;
    for _ in 0..20 {
        // The block comes due while someone holds the mixer, who lets go 3 ms later.
        let (held_tx, held) = mpsc::channel();
        let holder = {
            let mixer = Arc::clone(&mixer);
            std::thread::spawn(move || {
                let guard = mixer.lock();
                let _ = held_tx.send(());
                std::thread::sleep(Duration::from_millis(3));
                drop(guard);
            })
        };
        held.recv().expect("mixer held");
        let mut block = vec![0.0_f32; 8 * 9_600];
        rt.render_f32(&mut block, Duration::ZERO);
        silent += usize::from(block.iter().all(|s| *s == 0.0));
        holder.join().expect("holder");
    }
    assert_eq!(silent, 0, "of 20 blocks");
}
