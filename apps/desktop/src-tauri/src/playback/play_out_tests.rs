use super::*;
use crate::audio::audio_output::LiveAudioOutput;
use crate::audio::bus_matrix_types::BUS_LTC;
use crate::cart::types::TrackDto;
use rr_bwf::IxmlMetadata;
use rr_bwf::TrackFunction;
use rr_bwf::TrackInfo;

fn outputs_on(channels: u16) -> OutputMatrixStateDto {
    let mut out = LiveAudioOutput::new(16).snapshot();
    out.enabled = true;
    out.output_channels = channels;
    out.sample_rate = 48_000;
    out
}

/// Mix, boom from input 1, two lavs from inputs 2 and 4.
fn a_take() -> (Vec<TrackDto>, IxmlMetadata) {
    let mut tracks = crate::cart::engine_bridge::DesktopEngine::with_folders(None, None)
        .state
        .tracks;
    for (at, input) in [None, None, Some(0), Some(1), Some(3)]
        .into_iter()
        .enumerate()
    {
        tracks[at].input_source = input;
        tracks[at].role = if at < 2 { "MIX" } else { "ISO" }.into();
        (tracks[at].slate, tracks[at].ltc_channel) = (false, false);
    }
    let names = ["Mix L", "Mix R", "Boom", "Anna", "Ben"];
    let recorded = names.iter().zip(1_u16..).map(|(name, n)| TrackInfo {
        channel_index: n,
        interleave_index: n,
        name: (*name).into(),
        function: if n < 3 {
            TrackFunction::Mix
        } else {
            TrackFunction::Iso
        },
    });
    let file = IxmlMetadata {
        tracks: recorded.collect(),
        ..IxmlMetadata::default()
    };
    (tracks, file)
}

fn ways(to: &PlayTo, out: &OutputMatrixStateDto, solo: Option<usize>) -> Result<TakeWays, String> {
    let (tracks, file) = a_take();
    let ways = ways_of_take(to, out, &tracks, (5, Some(&file)), solo)?;
    ways.ok_or_else(|| "headphones".into())
}

#[test]
fn a_take_stays_in_the_headphones_unless_it_is_sent() {
    let why = ways(&PlayTo::default(), &outputs_on(16), None);
    assert_eq!(why, Err("headphones".into()));
}

#[test]
fn each_track_has_the_output_of_its_input() {
    let to = PlayTo {
        takes: TakesTo::Tracks,
        first_track: 9,
        ..PlayTo::default()
    };
    let all = ways(&to, &outputs_on(16), None).expect("sent");
    assert_eq!(all.ways, [(2, 8), (3, 9), (4, 11)], "the mix is not sent");
    assert_eq!(all.label, "3 tracks, each on its own output");
    let anna = ways(&to, &outputs_on(16), Some(3)).expect("sent");
    assert_eq!((anna.ways, anna.label.as_str()), (vec![(3, 9)], "OUT 10"));
    // Two of the outputs are not there: said by name.
    let some = ways(&to, &outputs_on(10), None).expect("sent");
    assert_eq!(some.ways, [(2, 8), (3, 9)]);
    assert!(some
        .label
        .contains("NOT SENT: Ben (this interface has no OUT 12"));
    let off = ways(&to, &LiveAudioOutput::new(16).snapshot(), None);
    assert!(off.is_err_and(|e| e.contains("HW OUT is off")));
}

#[test]
fn a_track_never_lands_on_what_the_cart_sends_there() {
    let to = PlayTo {
        takes: TakesTo::Tracks,
        ..PlayTo::default()
    };
    // OUT 1 to 8 are patched to the phones, mix, IFB, thumper and timecode.
    let why = ways(&to, &outputs_on(8), None).expect_err("all in use");
    assert!(why.contains("Boom (OUT 1 is HP L (Monitor))"), "{why}");
}

#[test]
fn the_mix_goes_to_a_pair_and_never_onto_timecode() {
    let mut to = PlayTo {
        takes: TakesTo::Pair,
        takes_pair: 3,
        ..PlayTo::default()
    };
    let mix = ways(&to, &outputs_on(8), None).expect("sent");
    assert_eq!((mix.ways, mix.gain), (vec![(0, 2), (1, 3)], 1.0));
    let boom = ways(&to, &outputs_on(8), Some(2)).expect("sent");
    assert_eq!(boom.ways, [(2, 2), (2, 3)]);
    // Without a mix: all of it, not too loud.
    let all = ways_of_take(&to, &outputs_on(8), &[], (2, None), None);
    let all = all.ok().flatten().expect("sent");
    assert_eq!((all.ways.len(), all.gain), (4, 0.5));
    to.takes_pair = 7;
    let mut out = outputs_on(8);
    out.ltc_out_enabled = true;
    assert_eq!(ways(&to, &out, None), Err("OUT 8 carries timecode".into()));
    out.ltc_out_enabled = false;
    assert!(ways(&to, &out, None).is_ok(), "no timecode, no reason");
    to.takes_pair = 8;
    assert!(ways(&to, &out, None).is_err_and(|e| e.contains("no OUT 9")));
}

#[test]
fn a_sound_comes_in_pieces_and_none_may_be_missing() {
    let s = Sounds::default();
    let format = (2, 48_000);
    assert!(s.add("a", format, 0, false, &[1, 0, 2, 0]).is_ok());
    assert!(s.get("a").is_err(), "not all of it is here");
    assert!(s.add("a", format, 2, true, &[3, 0, 0xff, 0xff]).is_ok());
    assert!(s.get("a").is_ok_and(|p| p.data == [1, 2, 3, -1]));
    assert!(s.add("b", format, 4, true, &[3, 0]).is_err());
    // Sent again from the start: the new one counts.
    assert!(s.add("a", (1, 44_100), 0, true, &[7, 0]).is_ok());
    assert!(s.get("a").is_ok_and(|p| p.data == [7] && p.rate == 44_100));
    assert!(s.add("c", (0, 48_000), 0, true, &[7, 0]).is_err());
}

#[test]
fn settings_say_what_would_not_be_heard() {
    let mut to = PlayTo::default();
    let off = LiveAudioOutput::new(16).snapshot();
    assert_eq!(view(&off, to.clone()).problem, None);
    to.songs = true;
    assert!(view(&off, to.clone()).problem.is_some());
    assert_eq!(view(&outputs_on(8), to.clone()).problem, None);
    to.click = 12;
    let dto = view(&outputs_on(8), to);
    assert!(dto.problem.is_some_and(|p| p.contains("no OUT 12")));
}

#[test]
fn click_and_thumper_sound_and_fade_to_nothing() {
    for (hz, len) in [(None, 1440), (Some(50.0), 6240)] {
        let (one, two) = (beat(hz, true, 48_000), beat(hz, false, 48_000));
        assert_eq!(one.data.len(), len);
        let top = |p: &Pcm| p.data.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
        assert!(
            top(&one) > top(&two) && top(&two) > 2000,
            "beat 1 is stronger"
        );
        assert!(one.data[len - 1].unsigned_abs() < 100);
    }
}

#[test]
fn the_timecode_of_a_song_has_an_output_of_its_own() {
    let mut out = outputs_on(16);
    let mut to = PlayTo {
        songs: true,
        songs_pair: 9,
        click: 11,
        ..PlayTo::default()
    };
    assert_eq!(song_tc(&out, &to, "25", "01:00:00:00"), Ok(None));
    to.song_tc = 12;
    let tc = song_tc(&out, &to, "25", "01:00:00:00").expect("free");
    let tc = tc.expect("wanted");
    assert_eq!((tc.start, tc.output), (90_000.0, 11));
    assert!(view(&out, to.clone()).problem.is_none());
    // 29.97 DF has no such number.
    assert!(song_tc(&out, &to, "29.97 DF", "01:01:00:00").is_err_and(|e| e.contains("START TC")));
    for taken in [9, 10, 11] {
        to.song_tc = taken;
        assert!(song_tc(&out, &to, "25", "01:00:00:00").is_err());
        assert!(view(&out, to.clone()).problem.is_some());
    }
    out.bus_routes[BUS_LTC].physical_channel = 13;
    out.ltc_out_enabled = true;
    to.song_tc = 13;
    let why = song_tc(&out, &to, "25", "01:00:00:00");
    assert!(why.is_err_and(|e| e.contains("carries timecode")));
    out.ltc_out_enabled = false;
    assert!(
        song_tc(&out, &to, "25", "01:00:00:00").is_ok(),
        "LTC OUT is off"
    );
    out.bus_routes[0].physical_channel = 13;
    assert!(
        song_tc(&out, &to, "25", "01:00:00:00").is_err(),
        "the phones"
    );
}
