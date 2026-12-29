//! What the operator hears. Solo, PFL, DIM and the headphone level act on the headphones only;
//! gain, phase, low cut and the automixer act on the headphones, mix and IFB buses.
//! Recorded tracks never pass through here: ISOs stay exactly as they came in.

use rr_core::{
    ChannelConditioning, DuganAutomixer, DuganMode, MixConditioningBank, MixSafetyLimiter,
    DIM_GAIN_LINEAR, MAX_TRACKS,
};

use crate::audio::bus_matrix_types::{TrackMixSendDto, OUTPUT_BUS_COUNT};
use crate::audio::talkback::TalkFrame;
use crate::cart::types::FullStateDto;

/// What feeds the headphones while nothing is soloed or PFL'd.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Source {
    Mix,
    /// The solo/PFL bus, silent while nothing is soloed.
    Solo,
    /// Take playback only: it reaches the headphones by itself, so no live sound is added.
    Playback,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrackListen {
    pub gain: f32,
    pub hpf_hz: f32,
    pub invert: bool,
    pub solo: bool,
    pub pfl: bool,
    pub auto_mix: bool,
    pub auto_weight_db: f32,
    /// Timecode is never heard.
    pub ltc: bool,
}

impl Default for TrackListen {
    fn default() -> Self {
        Self {
            gain: 1.0,
            hpf_hz: 0.0,
            invert: false,
            solo: false,
            pfl: false,
            auto_mix: false,
            auto_weight_db: 0.0,
            ltc: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct MonitorControls {
    pub tracks: Vec<TrackListen>,
    pub source: Source,
    /// Headphone level as a factor, DIM included.
    pub level: f32,
    pub limiter: bool,
}

impl MonitorControls {
    fn new(track_count: usize) -> Self {
        Self {
            tracks: vec![TrackListen::default(); track_count],
            source: Source::Mix,
            level: 0.78,
            limiter: true,
        }
    }

    pub fn of(state: &FullStateDto) -> Self {
        let m = &state.monitor;
        let level = f32::from(m.level_pct.min(100)) / 100.0;
        Self {
            tracks: state
                .tracks
                .iter()
                .map(|t| TrackListen {
                    gain: 10.0_f32.powf(t.gain_db / 20.0),
                    hpf_hz: t.hpf_hz,
                    invert: t.phase_invert,
                    solo: t.solo,
                    pfl: t.pfl,
                    auto_mix: t.dugan_mode == "AUTO",
                    auto_weight_db: t.dugan_weight_db,
                    ltc: t.ltc_channel,
                })
                .collect(),
            source: match m.source.as_str() {
                "SOLO" | "PFL" => Source::Solo,
                "PLAYBACK" => Source::Playback,
                _ => Source::Mix,
            },
            level: if m.dim {
                level * DIM_GAIN_LINEAR
            } else {
                level
            },
            limiter: m.mix_limiter_enabled,
        }
    }
}

/// One track's gains into every bus, worked out once per block (no `powf` per sample).
#[derive(Debug, Clone, Copy)]
pub struct TrackFeed {
    track: usize,
    src: usize,
    gain: f32,
    fader: f32,
    mix: (f32, f32),
    solo: (f32, f32),
    pfl: f32,
    ifb1: f32,
    ifb2: f32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct BusFrame {
    pub mix: (f32, f32),
    pub solo: (f32, f32),
    pub ifb1: f32,
    pub ifb2: f32,
}

/// Levels inside the output mixer, for the meters.
#[derive(Debug, Clone, Default)]
pub struct MixLevels {
    /// The outputs are on, so `tracks` were really measured.
    pub live: bool,
    /// Loudest sample of every track after gain, low cut, automixer and fader.
    pub tracks: Vec<f32>,
    /// What each strip multiplies its input by (0 = muted or fader down).
    pub strips: Vec<f32>,
    pub buses: [f32; OUTPUT_BUS_COUNT],
}

fn fader_gain(send: &TrackMixSendDto) -> f32 {
    if send.mute || send.fader_db <= -59.5 {
        0.0
    } else {
        10.0_f32.powf(send.fader_db / 20.0)
    }
}

pub struct MonitorBus {
    controls: MonitorControls,
    conditioning: Option<MixConditioningBank>,
    auto_mixer: Option<DuganAutomixer>,
    mix_limiter: MixSafetyLimiter,
    phones_limiter: MixSafetyLimiter,
    frame: Vec<f32>,
    /// What the automixer listens to: only tracks that are really in the mix.
    sense: Vec<f32>,
    auto_gains: Vec<f32>,
    /// Loudest sample of every track after its fader since the meters last looked.
    peaks: Vec<f32>,
}

impl MonitorBus {
    pub fn new(track_count: usize, sample_rate: u32) -> Self {
        let n = track_count.clamp(1, MAX_TRACKS);
        let mut bus = Self {
            controls: MonitorControls::new(n),
            conditioning: None,
            auto_mixer: None,
            mix_limiter: MixSafetyLimiter::new(sample_rate),
            phones_limiter: MixSafetyLimiter::new(sample_rate),
            frame: vec![0.0; n],
            sense: vec![0.0; n],
            auto_gains: vec![1.0; n],
            peaks: vec![0.0; n],
        };
        bus.set_sample_rate(sample_rate);
        bus
    }

    /// Filters and envelopes depend on the rate; call while no block is being rendered.
    pub fn set_sample_rate(&mut self, sample_rate: u32) {
        let n = self.frame.len();
        self.conditioning = MixConditioningBank::new(n, sample_rate).ok();
        self.auto_mixer = DuganAutomixer::new(n, sample_rate).ok();
        self.mix_limiter = MixSafetyLimiter::new(sample_rate);
        self.phones_limiter = MixSafetyLimiter::new(sample_rate);
        self.hand_out();
    }

    pub fn apply(&mut self, controls: MonitorControls) {
        if self.controls != controls {
            self.controls = controls;
            self.hand_out();
        }
    }

    fn hand_out(&mut self) {
        let c = &self.controls;
        for (i, t) in c.tracks.iter().enumerate() {
            if let Some(bank) = &mut self.conditioning {
                let _ = bank.set_channel(
                    i,
                    ChannelConditioning {
                        polarity_invert: t.invert,
                        hpf_hz: t.hpf_hz,
                        delay_ms: 0.0,
                    },
                );
            }
            if let Some(auto) = &self.auto_mixer {
                let mode = if t.auto_mix {
                    DuganMode::Auto
                } else {
                    DuganMode::Manual
                };
                auto.set_channel_mode(i, mode);
                auto.set_channel_weight_db(i, t.auto_weight_db);
            }
        }
        if let Some(auto) = &self.auto_mixer {
            auto.set_enabled(c.tracks.iter().any(|t| t.auto_mix));
        }
        self.mix_limiter.set_enabled(c.limiter);
        self.phones_limiter.set_enabled(c.limiter);
    }

    /// Gains for one track in the next block; `None` when nobody can hear it.
    pub fn feed(&self, track: usize, src: usize, send: &TrackMixSendDto) -> Option<TrackFeed> {
        let t = self.controls.tracks.get(track).copied().unwrap_or_default();
        let fader = fader_gain(send);
        // A mute always wins: whatever the operator cuts must not go on to the crew.
        let ifb = match (send.mute, send.ifb_pre) {
            (true, _) => 0.0,
            (_, true) => 1.0,
            (_, false) => fader,
        };
        let sent = ifb > 0.0 && (send.send_ifb1 || send.send_ifb2);
        if t.ltc || !(fader > 0.0 || t.pfl || sent) {
            return None;
        }
        let pan = (send.pan + 1.0) * 0.5;
        let panned = (fader * (1.0 - pan).sqrt(), fader * pan.sqrt());
        let when = |on: bool, g: (f32, f32)| if on { g } else { (0.0, 0.0) };
        Some(TrackFeed {
            track,
            src,
            gain: t.gain,
            fader,
            mix: when(send.send_mix, panned),
            solo: when(t.solo && !t.pfl, panned),
            pfl: if t.pfl {
                std::f32::consts::FRAC_1_SQRT_2
            } else {
                0.0
            },
            ifb1: if send.send_ifb1 { ifb } else { 0.0 },
            ifb2: if send.send_ifb2 { ifb } else { 0.0 },
        })
    }

    /// Post-fader levels since the last call, and what each strip does to its input.
    pub fn take_levels(
        &mut self,
        sends: &[TrackMixSendDto],
        tracks: &mut Vec<f32>,
        strips: &mut Vec<f32>,
    ) {
        tracks.clear();
        tracks.extend(self.peaks.iter_mut().map(std::mem::take));
        strips.clear();
        strips.extend(sends.iter().enumerate().map(|(i, send)| {
            let gain = self.controls.tracks.get(i).map_or(1.0, |t| t.gain);
            gain * fader_gain(send)
        }));
    }

    /// Mix one frame of hardware input into the buses.
    #[inline]
    pub fn mix_frame(&mut self, feeds: &[TrackFeed], input: &[f32]) -> BusFrame {
        let mut out = BusFrame::default();
        self.frame.fill(0.0);
        self.sense.fill(0.0);
        for f in feeds {
            let raw = input.get(f.src).copied().unwrap_or(0.0);
            let x = match &mut self.conditioning {
                Some(bank) => bank.process_sample(f.track, raw),
                None => raw,
            };
            if let Some(slot) = self.frame.get_mut(f.track) {
                *slot = x * f.gain;
            }
            if let Some(slot) = self.sense.get_mut(f.track).filter(|_| f.fader > 0.0) {
                *slot = x * f.gain;
            }
            // PFL is the bare input, whatever the strip does to it.
            out.solo.0 += raw * f.pfl;
            out.solo.1 += raw * f.pfl;
        }
        let auto_on = match &mut self.auto_mixer {
            Some(auto) if auto.is_enabled() => {
                auto.compute_frame_gains(&self.sense, &mut self.auto_gains);
                true
            }
            _ => false,
        };
        for f in feeds {
            let x = self.frame.get(f.track).copied().unwrap_or(0.0);
            out.ifb1 += x * f.ifb1;
            out.ifb2 += x * f.ifb2;
            let shared = if auto_on {
                x * self.auto_gains.get(f.track).copied().unwrap_or(1.0)
            } else {
                x
            };
            let after_fader = (shared * f.fader).abs();
            if let Some(peak) = self.peaks.get_mut(f.track) {
                *peak = peak.max(after_fader);
            }
            out.mix.0 += shared * f.mix.0;
            out.mix.1 += shared * f.mix.1;
            out.solo.0 += shared * f.solo.0;
            out.solo.1 += shared * f.solo.1;
        }
        out
    }

    /// Mix L/R as it leaves the cart: limited to -1 dBFS unless the operator turned that off.
    #[inline]
    pub fn limit_mix(&mut self, mix: (f32, f32)) -> (f32, f32) {
        self.mix_limiter.process_stereo(mix.0, mix.1)
    }

    /// Headphones: a solo or PFL is always heard at once, otherwise the chosen source. SLATE
    /// turns either down and puts the mixer's own voice on top.
    #[inline]
    pub fn phones(
        &mut self,
        mix: (f32, f32),
        solo: (f32, f32),
        source: Source,
        talk: &TalkFrame,
    ) -> (f32, f32) {
        let (l, r) = match source {
            Source::Mix => mix,
            Source::Solo => self.phones_limiter.process_stereo(solo.0, solo.1),
            Source::Playback => (0.0, 0.0),
        };
        let level = self.controls.level;
        let heard = |x: f32| (x * talk.phones_dim + talk.phones) * level;
        (heard(l), heard(r))
    }

    /// What the headphones carry in the next block.
    pub fn source(&self) -> Source {
        let engaged = |t: &TrackListen| !t.ltc && (t.solo || t.pfl);
        if self.controls.tracks.iter().any(engaged) {
            Source::Solo
        } else {
            self.controls.source
        }
    }

    /// Automixer gain reduction of a track (dB, 0 = none).
    pub fn gain_reduction_db(&self, track: usize) -> f32 {
        match &self.auto_mixer {
            Some(auto) if auto.is_enabled() => auto.gain_reduction_db(track),
            _ => 0.0,
        }
    }
}

#[cfg(test)]
#[path = "monitor_bus_tests.rs"]
mod tests;
