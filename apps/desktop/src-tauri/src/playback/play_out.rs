//! Where playback goes: the headphones and this computer, or the cart's own outputs, for example
//! into the console. Each take track can have an output of its own.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use rr_bwf::{IxmlMetadata, TrackFunction};
use rr_timecode::Timecode;
use serde::{Deserialize, Serialize};
use tauri::ipc::{InvokeBody, Request};
use tauri::State;

use crate::audio::bus_matrix_types::{OutputMatrixStateDto, BUS_LTC};
use crate::cart::commands::{lock_engine, SharedEngine};
use crate::cart::types::TrackDto;
use crate::playback::play_mix::{How, Pcm, PlayMix, Playing, SongTc, Way};
use crate::system::app_settings;
use crate::timecode::tc_clock::parse_frame_rate;

const OFF: &str = "HW OUT is off. Playback goes to the cart's outputs (Settings, Audio Engine): \
                   switch HW OUT on, or send playback to the headphones";
/// Of all sounds that are kept ready, as 16 bit: about 45 minutes.
const MAX_BYTES: usize = 500_000_000;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TakesTo {
    /// OUT 1/2 of the interface, or this computer.
    #[default]
    Headphones,
    /// The mix of the take on two outputs.
    Pair,
    /// Each track on its own output.
    Tracks,
}

/// Outputs count from 1.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PlayTo {
    pub takes: TakesTo,
    /// The first of the two outputs.
    pub takes_pair: usize,
    /// The output for a track that was recorded from input 1. The others follow in order.
    pub first_track: usize,
    /// Songs and pads go to two outputs of the cart, not to this computer.
    pub songs: bool,
    pub songs_pair: usize,
    /// An output for the click and one for the thumper. 0 = together with the song.
    pub click: usize,
    pub thumper: usize,
    /// An output for the timecode of the song. 0 = none.
    pub song_tc: usize,
}

impl Default for PlayTo {
    fn default() -> Self {
        Self {
            takes: TakesTo::Headphones,
            takes_pair: 1,
            first_track: 1,
            songs: false,
            songs_pair: 1,
            click: 0,
            thumper: 0,
            song_tc: 0,
        }
    }
}

/// Is `output` there, and may something be added to it? Timecode has to stay clean.
fn usable(out: &OutputMatrixStateDto, output: usize) -> Result<usize, String> {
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

fn pair(out: &OutputMatrixStateDto, first: usize) -> Result<[usize; 2], String> {
    Ok([usable(out, first)?, usable(out, first + 1)?])
}

/// The output for the timecode of songs. `None` = not wanted.
fn song_tc_output(out: &OutputMatrixStateDto, to: &PlayTo) -> Result<Option<usize>, String> {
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

fn function_of(file: Option<&IxmlMetadata>, channel: usize) -> Option<TrackFunction> {
    let tracks = &file?.tracks;
    let track = tracks
        .iter()
        .find(|t| usize::from(t.interleave_index) == channel + 1)?;
    Some(track.function)
}

fn each_track(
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

/// Sounds the page has handed over, ready to be played.
#[derive(Default)]
pub struct Sounds(Mutex<BTreeMap<String, Kept>>);

enum Kept {
    Coming(Pcm),
    Ready(Arc<Pcm>),
}

impl Kept {
    fn bytes(&self) -> usize {
        let pcm = match self {
            Self::Coming(p) => p,
            Self::Ready(p) => p,
        };
        pcm.data.len() * 2
    }
}

impl Sounds {
    fn lock(&self) -> Result<std::sync::MutexGuard<'_, BTreeMap<String, Kept>>, String> {
        self.0.lock().map_err(|_| "the sounds are gone".to_owned())
    }

    /// One more piece, 16 bit little endian. `at` = samples before it.
    fn add(
        &self,
        name: &str,
        format: (usize, u32),
        at: usize,
        last: bool,
        piece: &[u8],
    ) -> Result<(), String> {
        let (channels, rate) = format;
        if !(1..=2).contains(&channels) || !(8_000..=384_000).contains(&rate) {
            return Err("not a sound this can play".into());
        }
        let mut all = self.lock()?;
        let others: usize = all
            .iter()
            .filter(|(n, _)| *n != name)
            .map(|(_, k)| k.bytes())
            .sum();
        let mut pcm = match all.remove(name) {
            Some(Kept::Coming(pcm)) if at > 0 => pcm,
            _ => Pcm {
                data: Vec::new(),
                channels,
                rate,
            },
        };
        if pcm.data.len() != at {
            return Err("a piece of the sound is missing".into());
        }
        if others + at * 2 + piece.len() > MAX_BYTES {
            return Err("too many sounds are loaded".into());
        }
        let samples = piece
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| i16::from_le_bytes(*b));
        pcm.data.extend(samples);
        let kept = match last {
            true => Kept::Ready(Arc::new(pcm)),
            false => Kept::Coming(pcm),
        };
        all.insert(name.to_owned(), kept);
        Ok(())
    }

    fn get(&self, name: &str) -> Result<Arc<Pcm>, String> {
        match self.lock()?.get(name) {
            Some(Kept::Ready(pcm)) => Ok(Arc::clone(pcm)),
            _ => Err("this sound is not loaded yet".into()),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayToDto {
    settings: PlayTo,
    outputs: u16,
    /// Why songs, or takes, would not be heard now.
    problem: Option<String>,
}

fn view(out: &OutputMatrixStateDto, settings: PlayTo) -> PlayToDto {
    let songs = settings.songs.then(|| {
        pair(out, settings.songs_pair)?;
        let extra = [settings.click, settings.thumper];
        extra
            .iter()
            .filter(|o| **o > 0)
            .try_for_each(|o| usable(out, *o).map(|_| ()))?;
        song_tc_output(out, &settings).map(|_| ())
    });
    let takes = match settings.takes {
        TakesTo::Headphones => None,
        TakesTo::Pair => Some(pair(out, settings.takes_pair).map(|_| ())),
        TakesTo::Tracks => Some(out.enabled.then_some(()).ok_or_else(|| OFF.to_owned())),
    };
    let problem = [songs, takes].into_iter().flatten().find_map(Result::err);
    PlayToDto {
        outputs: if out.enabled { out.output_channels } else { 0 },
        settings,
        problem,
    }
}

#[tauri::command(async)]
pub fn get_play_to(engine: State<'_, SharedEngine>) -> Result<PlayToDto, String> {
    let g = lock_engine(&engine)?;
    Ok(view(&g.audio_out.snapshot(), g.audio_out.play_to.clone()))
}

#[tauri::command(async)]
pub fn set_play_to(engine: State<'_, SharedEngine>, settings: PlayTo) -> Result<PlayToDto, String> {
    app_settings::update(|s| s.play_to = settings.clone())?;
    let mut g = lock_engine(&engine)?;
    g.audio_out.play_to = settings.clone();
    Ok(view(&g.audio_out.snapshot(), settings))
}

/// Raw 16 bit samples; what they are is in the headers.
#[tauri::command(async)]
pub fn load_sound(sounds: State<'_, Sounds>, request: Request<'_>) -> Result<(), String> {
    let InvokeBody::Raw(piece) = request.body() else {
        return Err("the sound did not come as bytes".into());
    };
    let header = |name: &str| {
        let value = request.headers().get(name).and_then(|v| v.to_str().ok());
        value.ok_or_else(|| format!("{name} is missing"))
    };
    let number = |name: &str| {
        let text = header(name)?;
        text.parse::<usize>()
            .map_err(|_| format!("{name} is no number"))
    };
    let rate = u32::try_from(number("x-rate")?).unwrap_or(0);
    let last = header("x-last")? == "1";
    let format = (number("x-channels")?, rate);
    sounds.add(header("x-name")?, format, number("x-at")?, last, piece)
}

#[tauri::command(async)]
pub fn forget_sound(sounds: State<'_, Sounds>, name: String) -> Result<(), String> {
    let gone = sounds.lock()?.remove(&name);
    drop(gone);
    Ok(())
}

/// What is needed to play something, so that the engine is free again.
struct Outputs {
    mix: Arc<Mutex<PlayMix>>,
    out: OutputMatrixStateDto,
    to: PlayTo,
    /// Of the project.
    fps: String,
}

fn outputs(engine: &State<'_, SharedEngine>) -> Result<Outputs, String> {
    let g = lock_engine(engine)?;
    Ok(Outputs {
        mix: Arc::clone(&g.audio_out.play),
        out: g.audio_out.snapshot(),
        to: g.audio_out.play_to.clone(),
        fps: g.state.fps.clone(),
    })
}

fn with<T>(mix: &Mutex<PlayMix>, f: impl FnOnce(&mut PlayMix) -> T) -> Result<T, String> {
    let mut mix = mix.lock().map_err(|_| "playback has stopped".to_owned())?;
    Ok(f(&mut mix))
}

/// `start`: the timecode at the beginning of the song.
fn song_tc(
    out: &OutputMatrixStateDto,
    to: &PlayTo,
    fps: &str,
    start: &str,
) -> Result<Option<SongTc>, String> {
    let Some(output) = song_tc_output(out, to)? else {
        return Ok(None);
    };
    let rate = parse_frame_rate(fps);
    let start = Timecode::parse(start.trim(), rate)
        .and_then(|tc| tc.to_frame_count(rate))
        .map_err(|_| {
            format!("'{start}' is no timecode at {fps} fps. Change the START TC of the song")
        })?;
    Ok(Some(SongTc {
        start: start as f64,
        rate,
        output,
    }))
}

/// Extras of a song.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SongExtras {
    fade_in_secs: f64,
    /// The timecode at its beginning.
    start_tc: Option<String>,
}

/// Play a sound that was loaded, on the outputs for songs.
#[tauri::command(async)]
pub fn play_sound(
    engine: State<'_, SharedEngine>,
    sounds: State<'_, Sounds>,
    name: String,
    from_secs: f64,
    speed: f64,
    repeat_secs: Option<(f64, f64)>,
    extras: Option<SongExtras>,
) -> Result<(), String> {
    let pcm = sounds.get(&name)?;
    let Outputs { mix, out, to, fps } = outputs(&engine)?;
    let [l, r] = pair(&out, to.songs_pair)?;
    let extras = extras.unwrap_or_default();
    let tc = match &extras.start_tc {
        Some(start) => song_tc(&out, &to, &fps, start)?,
        None => None,
    };
    let how = How {
        from_secs,
        speed,
        repeat_secs,
        ways: vec![(0, l), (1, r)],
        fade_in_secs: extras.fade_in_secs,
        tc,
    };
    with(&mix, |m| m.play(&name, pcm, how))
}

/// Without a name: all of them, but no take.
#[tauri::command(async)]
pub fn stop_sound(
    engine: State<'_, SharedEngine>,
    name: Option<String>,
    fade_secs: Option<f64>,
) -> Result<(), String> {
    let mix = outputs(&engine)?.mix;
    with(&mix, |m| match &name {
        Some(name) => m.fade_out(name, fade_secs.unwrap_or(0.0)),
        None => m.stop_sounds(),
    })
}

/// The page has started afresh and knows nothing of what was loaded or plays.
#[tauri::command(async)]
pub fn forget_all_sounds(
    engine: State<'_, SharedEngine>,
    sounds: State<'_, Sounds>,
) -> Result<(), String> {
    let mix = outputs(&engine)?.mix;
    with(&mix, PlayMix::stop_sounds)?;
    let gone = std::mem::take(&mut *sounds.lock()?);
    drop(gone);
    Ok(())
}

/// What plays, and where it is.
#[tauri::command(async)]
pub fn playing_sounds(engine: State<'_, SharedEngine>) -> Result<Vec<Playing>, String> {
    let mix = outputs(&engine)?.mix;
    with(&mix, PlayMix::playing)
}

/// One beat of the click or the thumper, as the page makes them on this computer.
fn beat(thumper_hz: Option<f64>, accent: bool, rate: u32) -> Pcm {
    use std::f64::consts::TAU;
    let secs = if thumper_hz.is_some() { 0.13 } else { 0.03 };
    let sample = |n: usize| {
        let t = n as f64 / f64::from(rate);
        let value = match thumper_hz {
            Some(hz) => {
                let top = if accent { 0.35 } else { 0.18 };
                let up = (t / 0.008).min(1.0);
                let down = (0.001_f64 / top).powf(((t - 0.008) / (secs - 0.008)).max(0.0));
                (TAU * hz.clamp(30.0, 70.0) * t).sin() * top * up * down
            }
            None => {
                let (hz, top) = if accent {
                    (1600.0, 0.2)
                } else {
                    (1000.0, 0.12)
                };
                let saw = (hz * t).fract();
                let triangle = 4.0 * (saw - 0.5).abs() - 1.0;
                triangle * top * (0.001_f64 / top).powf(t / secs)
            }
        };
        (value * 32767.0) as i16
    };
    Pcm {
        data: (0..(secs * f64::from(rate)) as usize).map(sample).collect(),
        channels: 1,
        rate,
    }
}

/// `thumper_hz`: the thumper, otherwise the click.
#[tauri::command(async)]
pub fn play_beat(
    engine: State<'_, SharedEngine>,
    thumper_hz: Option<f64>,
    accent: bool,
) -> Result<(), String> {
    let Outputs { mix, out, to, .. } = outputs(&engine)?;
    let own = if thumper_hz.is_some() {
        to.thumper
    } else {
        to.click
    };
    let ways = match own {
        0 => pair(&out, to.songs_pair)?.map(|o| (0, o)).to_vec(),
        own => vec![(0, usable(&out, own)?)],
    };
    let name = if thumper_hz.is_some() {
        "thumper"
    } else {
        "click"
    };
    let pcm = Arc::new(beat(thumper_hz, accent, out.sample_rate.max(8_000)));
    let how = How {
        speed: 1.0,
        ways,
        ..How::default()
    };
    with(&mix, |m| m.play(name, pcm, how))
}

#[cfg(test)]
#[path = "play_out_tests.rs"]
mod tests;
