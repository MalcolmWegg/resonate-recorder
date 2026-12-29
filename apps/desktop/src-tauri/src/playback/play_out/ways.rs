//! Which output each part of a take goes to.

use super::{PlayTo, TakesTo, OFF};
use crate::audio::bus_matrix_types::{OutputMatrixStateDto, BUS_LTC};
use crate::cart::types::TrackDto;
use crate::playback::play_mix::Way;
use rr_bwf::{IxmlMetadata, TrackFunction};

/// Is `output` there, and may something be added to it? Timecode has to stay clean.
pub(super) fn usable(out: &OutputMatrixStateDto, output: usize) -> Result<usize, String> {
    if !out.enabled {
        return Err(OFF.to_owned());
    }
    let count = usize::from(out.output_channels);
    if output == 0 || output > count {
        return Err(format!("this interface has no OUT {output}, only {count}"));
    }
    let ltc = out.bus_routes.get(BUS_LTC);
    let is_ltc = ltc.is_some_and(|r| usize::from(r.physical_channel) == output);
    if is_ltc && out.ltc_out_enabled {
        return Err(format!("OUT {output} carries timecode"));
    }
    Ok(output - 1)
}

pub(super) fn pair(out: &OutputMatrixStateDto, first: usize) -> Result<[usize; 2], String> {
    Ok([usable(out, first)?, usable(out, first + 1)?])
}

/// The output for the timecode of songs. `None` = not wanted.
pub(super) fn song_tc_output(
    out: &OutputMatrixStateDto,
    to: &PlayTo,
) -> Result<Option<usize>, String> {
    let wanted = to.song_tc;
    if wanted == 0 {
        return Ok(None);
    }
    if [to.songs_pair, to.songs_pair + 1, to.click, to.thumper].contains(&wanted) {
        return Err(format!(
            "OUT {wanted} plays the song, the click or the thumper: its timecode needs an output of its own"
        ));
    }
    let routes = &out.bus_routes;
    let bus = routes.iter().enumerate().find(|(i, r)| {
        // LTC OUT that is off leaves its output free.
        usize::from(r.physical_channel) == wanted && *i != BUS_LTC
    });
    if let Some((_, bus)) = bus {
        return Err(format!(
            "OUT {wanted} is {}: the timecode of songs needs an output of its own",
            bus.bus_label
        ));
    }
    usable(out, wanted).map(Some)
}

/// What a take plays where.
#[derive(Debug, Default, PartialEq)]
pub struct TakeWays {
    /// Channel of the file (from 0), output (from 0).
    pub ways: Vec<Way>,
    pub gain: f32,
    pub label: String,
}

/// `None` = the headphones, as ever.
pub fn ways_of_take(
    to: &PlayTo,
    out: &OutputMatrixStateDto,
    tracks: &[TrackDto],
    (channels, file): (usize, Option<&IxmlMetadata>),
    solo: Option<usize>,
) -> Result<Option<TakeWays>, String> {
    match to.takes {
        TakesTo::Headphones => Ok(None),
        TakesTo::Pair => {
            let [l, r] = pair(out, to.takes_pair)?;
            let label = format!("OUT {}/{}", l + 1, r + 1);
            let is_mix = |n: usize| function_of(file, n) == Some(TrackFunction::Mix);
            let (ways, gain) = match solo {
                Some(track) => (vec![(track, l), (track, r)], 1.0),
                None if channels > 1 && is_mix(0) && is_mix(1) => (vec![(0, l), (1, r)], 1.0),
                // No mix in it: all of them, in the middle.
                None => {
                    let all = (0..channels).flat_map(|n| [(n, l), (n, r)]);
                    (all.collect(), 1.0 / channels.max(1) as f32)
                }
            };
            Ok(Some(TakeWays { ways, gain, label }))
        }
        TakesTo::Tracks => each_track(to, out, tracks, file, solo).map(Some),
    }
}

pub(super) fn function_of(file: Option<&IxmlMetadata>, channel: usize) -> Option<TrackFunction> {
    let tracks = &file?.tracks;
    let track = tracks
        .iter()
        .find(|t| usize::from(t.interleave_index) == channel + 1)?;
    Some(track.function)
}

pub(super) fn each_track(
    to: &PlayTo,
    out: &OutputMatrixStateDto,
    tracks: &[TrackDto],
    file: Option<&IxmlMetadata>,
    solo: Option<usize>,
) -> Result<TakeWays, String> {
    if !out.enabled {
        return Err(OFF.to_owned());
    }
    let recorded = file.map(|x| x.tracks.as_slice()).unwrap_or_default();
    let (mut ways, mut left_out) = (Vec::new(), Vec::new());
    for t in recorded {
        let channel = usize::from(t.interleave_index).wrapping_sub(1);
        let track = tracks.get(usize::from(t.channel_index).wrapping_sub(1));
        let input = track.filter(|t| {
            // The mix is made of the others: it goes out only when it is asked for alone.
            !t.ltc_channel && !t.slate && (t.role != "MIX" || solo.is_some())
        });
        let Some(input) = input.and_then(|t| t.input_source) else {
            continue;
        };
        if solo.is_some_and(|s| s != channel) {
            continue;
        }
        let output = input + to.first_track.max(1);
        // What the cart sends there stays alone: phones, mix and IFB.
        let bus = out
            .bus_routes
            .iter()
            .find(|r| usize::from(r.physical_channel) == output);
        match (usable(out, output), bus) {
            (Ok(output), None) => ways.push((channel, output)),
            (Ok(_), Some(bus)) => {
                left_out.push(format!("{} (OUT {output} is {})", t.name, bus.bus_label));
            }
            (Err(why), _) => left_out.push(format!("{} ({why})", t.name)),
        }
    }
    let not = left_out.join(", ");
    if ways.is_empty() {
        return Err(match left_out.is_empty() {
            true => "no track of this take has an input here, so none has an output".into(),
            false => format!("no track can be sent: {not}"),
        });
    }
    let mut label = match ways.as_slice() {
        [(_, output)] => format!("OUT {}", output + 1),
        all => format!("{} tracks, each on its own output", all.len()),
    };
    if !left_out.is_empty() {
        label.push_str(&format!(". NOT SENT: {not}"));
    }
    Ok(TakeWays {
        ways,
        gain: 1.0,
        label,
    })
}
