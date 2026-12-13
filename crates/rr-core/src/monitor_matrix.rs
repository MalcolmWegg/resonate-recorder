//! Zero-allocation lock-free real-time Headphone Monitor Matrix & Comms Router.
//!
//! Implements `docs/AUDIO_PIPELINE.md` §5–6, Q11 (Exclusive/Additive Solo), Q12 (Stereo Link),
//! Q48 (Voice Slate routing), and Q62 (Separate `SLATE` vs hard-blocked `PRIVATE LINE (PL)`).

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering};

use crate::bitset::{AtomicChannelBitset, ChannelBitset, MAX_TRACKS};
use crate::dugan::DuganAutomixer;
use crate::error::{CoreError, Result};
use crate::mix_dsp::{MixConditioningBank, MixSafetyLimiter};

pub use crate::monitor_types::{
    CommsState, HeadphoneOutputMode, MonitorFrameOut, MonitorSource, SoloMode, DIM_GAIN_LINEAR,
};

/// Lock-free real-time monitor matrix supporting up to 512 channels.
pub struct MonitorMatrix {
    channels: usize,
    gains: Vec<AtomicU32>,
    pans: Vec<AtomicU32>,
    muted: AtomicChannelBitset,
    soloed: AtomicChannelBitset,
    pfled: AtomicChannelBitset,
    stereo_linked_next: AtomicChannelBitset,
    ltc_excluded: AtomicChannelBitset,
    monitor_source: AtomicU8,
    solo_mode: AtomicU8,
    output_mode: AtomicU8,
    dim_active: AtomicBool,
    hp_muted: AtomicBool,
    slate_active: AtomicBool,
    private_line_active: AtomicBool,
    print_slate_to_all_armed: AtomicBool,
    dugan_gains_scratch: Vec<f32>,
    conditioned_scratch: Vec<f32>,
}

impl MonitorMatrix {
    /// Pre-allocate monitor matrix for `channels` (`1..=512`).
    pub fn new(channels: usize) -> Result<Self> {
        if channels == 0 || channels > MAX_TRACKS {
            return Err(CoreError::InvalidChannelCount {
                channels,
                max: MAX_TRACKS,
            });
        }
        let mut gains = Vec::with_capacity(channels);
        let mut pans = Vec::with_capacity(channels);
        for _ in 0..channels {
            gains.push(AtomicU32::new(1.0_f32.to_bits()));
            pans.push(AtomicU32::new(0.0_f32.to_bits()));
        }
        Ok(Self {
            channels,
            gains,
            pans,
            muted: AtomicChannelBitset::empty(),
            soloed: AtomicChannelBitset::empty(),
            pfled: AtomicChannelBitset::empty(),
            stereo_linked_next: AtomicChannelBitset::empty(),
            ltc_excluded: AtomicChannelBitset::empty(),
            monitor_source: AtomicU8::new(MonitorSource::CartMixLr as u8),
            solo_mode: AtomicU8::new(SoloMode::Exclusive as u8),
            output_mode: AtomicU8::new(HeadphoneOutputMode::LocalWasapiTap as u8),
            dim_active: AtomicBool::new(false),
            hp_muted: AtomicBool::new(false),
            slate_active: AtomicBool::new(false),
            private_line_active: AtomicBool::new(false),
            print_slate_to_all_armed: AtomicBool::new(false),
            dugan_gains_scratch: vec![1.0; channels],
            conditioned_scratch: vec![0.0; channels],
        })
    }

    #[inline]
    pub fn set_solo_mode(&self, mode: SoloMode) {
        self.solo_mode.store(mode as u8, Ordering::Relaxed);
    }

    #[inline]
    pub fn set_output_mode(&self, mode: HeadphoneOutputMode) {
        self.output_mode.store(mode as u8, Ordering::Relaxed);
    }

    #[inline]
    pub fn output_mode(&self) -> HeadphoneOutputMode {
        match self.output_mode.load(Ordering::Relaxed) {
            1 => HeadphoneOutputMode::DvsAsioOut,
            2 => HeadphoneOutputMode::DualSimultaneous,
            _ => HeadphoneOutputMode::LocalWasapiTap,
        }
    }

    #[inline]
    pub fn set_monitor_source(&self, src: MonitorSource) {
        self.monitor_source.store(src as u8, Ordering::Relaxed);
    }

    #[inline]
    pub fn set_dim(&self, dim: bool) {
        self.dim_active.store(dim, Ordering::Relaxed);
    }

    #[inline]
    pub fn set_hp_mute(&self, muted: bool) {
        self.hp_muted.store(muted, Ordering::Relaxed);
    }

    /// Configure Q62/Q48 Slate & Private Line comms state.
    #[inline]
    pub fn set_comms(&self, comms: CommsState) {
        self.slate_active
            .store(comms.slate_active, Ordering::Relaxed);
        self.private_line_active
            .store(comms.private_line_active, Ordering::Relaxed);
        self.print_slate_to_all_armed
            .store(comms.print_slate_to_all_armed, Ordering::Relaxed);
    }

    /// Read current Comms state.
    #[inline]
    pub fn comms(&self) -> CommsState {
        CommsState {
            slate_active: self.slate_active.load(Ordering::Relaxed),
            private_line_active: self.private_line_active.load(Ordering::Relaxed),
            print_slate_to_all_armed: self.print_slate_to_all_armed.load(Ordering::Relaxed),
        }
    }

    /// Exclude an LTC input channel from headphone monitoring (`MIXER_JUDGMENT.md` §4).
    #[inline]
    pub fn set_ltc_excluded(&self, ch: usize, excluded: bool) {
        if excluded {
            self.ltc_excluded.set(ch);
        } else {
            self.ltc_excluded.clear(ch);
        }
    }

    /// Link adjacent stereo pair `(ch, ch + 1)` (Q12: links Solo, Mute, Trim, hard L/R Pan).
    pub fn set_stereo_link(&self, ch: usize, linked: bool) {
        if ch + 1 >= self.channels {
            return;
        }
        if linked {
            self.stereo_linked_next.set(ch);
            self.pans[ch].store((-1.0_f32).to_bits(), Ordering::Relaxed);
            self.pans[ch + 1].store(1.0_f32.to_bits(), Ordering::Relaxed);
        } else {
            self.stereo_linked_next.clear(ch);
        }
    }

    /// Set linear gain trim for `ch` (propagates to stereo-linked partner).
    #[inline]
    pub fn set_gain(&self, ch: usize, gain: f32) {
        let clamped = gain.clamp(0.0, 4.0);
        if let Some(g) = self.gains.get(ch) {
            g.store(clamped.to_bits(), Ordering::Relaxed);
        }
        if let Some(partner) = self.linked_partner(ch) {
            self.gains[partner].store(clamped.to_bits(), Ordering::Relaxed);
        }
    }

    /// Set stereo pan (`-1.0` = hard Left, `0.0` = Center, `+1.0` = hard Right).
    #[inline]
    pub fn set_pan(&self, ch: usize, pan: f32) {
        if let Some(p) = self.pans.get(ch) {
            p.store(pan.clamp(-1.0, 1.0).to_bits(), Ordering::Relaxed);
        }
    }

    /// Set mute on `ch` (propagates to stereo-linked partner).
    #[inline]
    pub fn set_mute(&self, ch: usize, muted: bool) {
        set_bit(&self.muted, ch, muted);
        if let Some(partner) = self.linked_partner(ch) {
            set_bit(&self.muted, partner, muted);
        }
    }

    /// Toggle or set Solo on `ch` honoring Q11 Exclusive/Additive mode & Q12 stereo linking.
    pub fn set_solo(&self, ch: usize, active: bool) {
        let exclusive = self.solo_mode.load(Ordering::Relaxed) == SoloMode::Exclusive as u8;
        if active && exclusive {
            self.soloed.clear_all();
        }
        set_bit(&self.soloed, ch, active);
        if let Some(partner) = self.linked_partner(ch) {
            set_bit(&self.soloed, partner, active);
        }
    }

    /// Toggle or set PFL on `ch` honoring Q11 Exclusive/Additive mode & Q12 stereo linking.
    pub fn set_pfl(&self, ch: usize, active: bool) {
        let exclusive = self.solo_mode.load(Ordering::Relaxed) == SoloMode::Exclusive as u8;
        if active && exclusive {
            self.pfled.clear_all();
        }
        set_bit(&self.pfled, ch, active);
        if let Some(partner) = self.linked_partner(ch) {
            set_bit(&self.pfled, partner, active);
        }
    }

    /// 1-tap `CLEAR SOLOS` (Q11).
    #[inline]
    pub fn clear_solos(&self) {
        self.soloed.clear_all();
        self.pfled.clear_all();
    }

    /// Snapshot of currently soloed channels.
    #[inline]
    pub fn soloed_snapshot(&self) -> ChannelBitset {
        self.soloed.snapshot()
    }

    /// Process one multi-channel input frame on the RT thread (zero allocations, zero locks).
    ///
    /// `comms_mic` is the mixer's talkback microphone sample.
    pub fn process_frame(
        &mut self,
        input_frame: &[f32],
        comms_mic: f32,
        mut conditioning: Option<&mut MixConditioningBank>,
        dugan: Option<&mut DuganAutomixer>,
        limiter: Option<&mut MixSafetyLimiter>,
    ) -> MonitorFrameOut {
        let n = self.channels.min(input_frame.len());
        let muted = self.muted.snapshot();
        let soloed = self.soloed.snapshot();
        let pfled = self.pfled.snapshot();
        let ltc_ex = self.ltc_excluded.snapshot();

        for c in 0..n {
            let raw = if ltc_ex.contains(c) {
                0.0
            } else {
                input_frame[c]
            };
            self.conditioned_scratch[c] = match conditioning.as_deref_mut() {
                Some(bank) => bank.process_sample(c, raw),
                None => raw,
            };
        }

        match dugan {
            Some(d) => d.compute_frame_gains(
                &self.conditioned_scratch[..n],
                &mut self.dugan_gains_scratch[..n],
            ),
            None => self.dugan_gains_scratch[..n].fill(1.0),
        }

        let any_pfl = pfled.any();
        let any_solo = soloed.any();
        let mut mix_l = 0.0_f32;
        let mut mix_r = 0.0_f32;
        let mut solo_l = 0.0_f32;
        let mut solo_r = 0.0_f32;

        for c in 0..n {
            if ltc_ex.contains(c) {
                continue;
            }
            let raw = input_frame[c];
            let gain = f32::from_bits(self.gains[c].load(Ordering::Relaxed));
            let pan = f32::from_bits(self.pans[c].load(Ordering::Relaxed));
            let (pan_l, pan_r) = equal_power_pan(pan);
            let is_muted = muted.contains(c);

            // PFL is strictly pre-fader, pre-pan, pre-mute (`AUDIO_PIPELINE.md` §5).
            if pfled.contains(c) {
                solo_l += raw * 0.707_106_77;
                solo_r += raw * 0.707_106_77;
            } else if soloed.contains(c) && !is_muted {
                let s = self.conditioned_scratch[c] * gain * self.dugan_gains_scratch[c];
                solo_l += s * pan_l;
                solo_r += s * pan_r;
            }

            if !is_muted {
                let s = self.conditioned_scratch[c] * gain * self.dugan_gains_scratch[c];
                mix_l += s * pan_l;
                mix_r += s * pan_r;
            }
        }

        let slate = self.slate_active.load(Ordering::Relaxed);
        let pl = self.private_line_active.load(Ordering::Relaxed);

        // Q62: SLATE injects into Mix L/R + Video Village + HP; PL is HARD-BLOCKED from all of them.
        if slate {
            mix_l += comms_mic;
            mix_r += comms_mic;
        }
        let (cart_mix_l, cart_mix_r) = match limiter {
            Some(lim) => lim.process_stereo(mix_l, mix_r),
            None => (mix_l, mix_r),
        };
        let video_village_l = cart_mix_l;
        let video_village_r = cart_mix_r;

        // Monitor source selection (PFL/Solo automatically audition when engaged, or explicit selector).
        let src = self.monitor_source.load(Ordering::Relaxed);
        let use_solo_bus = any_pfl
            || any_solo
            || src == MonitorSource::PflBus as u8
            || src == MonitorSource::SoloBus as u8;
        let (mut hp_l, mut hp_r) = if use_solo_bus {
            (solo_l, solo_r)
        } else {
            (cart_mix_l, cart_mix_r)
        };

        // Dim headphones (-20 dB) when Dim button is pressed OR during active Slate.
        if self.dim_active.load(Ordering::Relaxed) || slate {
            hp_l *= DIM_GAIN_LINEAR;
            hp_r *= DIM_GAIN_LINEAR;
        }
        if slate {
            hp_l += comms_mic * 0.5;
            hp_r += comms_mic * 0.5;
        }
        if self.hp_muted.load(Ordering::Relaxed) {
            hp_l = 0.0;
            hp_r = 0.0;
        }

        // Q62: Private Line feeds Boom Op / A2 IFB bus EXCLUSIVELY (plus program mix reference).
        let boom_ifb = if pl {
            comms_mic
        } else {
            (cart_mix_l + cart_mix_r) * 0.5
        };

        MonitorFrameOut {
            headphone_l: hp_l,
            headphone_r: hp_r,
            cart_mix_l,
            cart_mix_r,
            video_village_l,
            video_village_r,
            boom_ifb,
        }
    }

    #[inline]
    fn linked_partner(&self, ch: usize) -> Option<usize> {
        if self.stereo_linked_next.contains(ch) && ch + 1 < self.channels {
            Some(ch + 1)
        } else if ch > 0 && self.stereo_linked_next.contains(ch - 1) {
            Some(ch - 1)
        } else {
            None
        }
    }
}

#[inline]
fn set_bit(bs: &AtomicChannelBitset, idx: usize, val: bool) {
    if val {
        bs.set(idx);
    } else {
        bs.clear(idx);
    }
}

/// Constant-power stereo pan law (`pan in [-1.0, +1.0]`).
#[inline]
fn equal_power_pan(pan: f32) -> (f32, f32) {
    let angle = (pan.clamp(-1.0, 1.0) + 1.0) * std::f32::consts::FRAC_PI_4;
    (angle.cos(), angle.sin())
}
