//! Incoming timecode that slowly runs away from the sound card: two clocks that are not locked
//! to each other. The file counts samples from its first one, so it cannot follow.

/// Off by less than this is as good as locked.
const QUARTER: f64 = 0.25;
/// Sound that went missing is replaced within this time, and then the two agree again.
const SETTLED_SECS: f64 = 10.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Drift {
    /// Frames the timecode is ahead of the take (negative: behind).
    pub frames: f64,
    /// Parts per million between the two clocks.
    pub ppm: f64,
}

impl Drift {
    /// How far, in steps that do not change all the time.
    pub fn in_words(&self) -> String {
        let far = self.frames.abs();
        let how = match far {
            _ if far < 0.5 => "¼ frame".to_owned(),
            _ if far < 1.0 => "½ frame".to_owned(),
            _ if far < 2.0 => "1 frame".to_owned(),
            _ => format!("{} frames", far.floor()),
        };
        let side = if self.frames > 0.0 { "ahead" } else { "behind" };
        format!("{how} {side}")
    }
}

/// Watches one take.
#[derive(Debug, Clone, Copy, Default)]
pub struct DriftWatch {
    /// Capture frame since when it has been off all the time.
    since: Option<u64>,
    now: Option<Drift>,
}

impl DriftWatch {
    /// `off`: samples the timecode is ahead of the take. `gone`: samples since the take began.
    pub fn look(&mut self, off: f64, gone: f64, samples_per_frame: f64, abs: u64, rate: u32) {
        let frames = off / samples_per_frame.max(1.0);
        if frames.abs() < QUARTER {
            *self = Self::default();
            return;
        }
        let since = *self.since.get_or_insert(abs);
        if abs.saturating_sub(since) as f64 >= SETTLED_SECS * f64::from(rate) {
            let ppm = off / gone.max(1.0) * 1e6;
            self.now = Some(Drift { frames, ppm });
        }
    }

    pub fn drift(&self) -> Option<Drift> {
        self.now
    }
}
