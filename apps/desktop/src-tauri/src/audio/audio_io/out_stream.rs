//! Opens an output, whatever kind of device it is and in whatever form it takes its samples.

use std::any::Any;
use std::time::Duration;

use cpal::traits::{DeviceTrait, StreamTrait};
use cpal::SampleFormat;

use super::devices::{Kind, OpenDevice};
use super::pro_audio::ProAudio;

/// A running stream; it stops when this is dropped.
pub type Stream = Box<dyn Any>;

/// Time until the first sample of a block of `frames` is heard. On Linux the audio library
/// reports no delay at all, but there every block fills the card's buffer to the top, so
/// whatever the block leaves over is still waiting to be played before it.
fn output_latency(reported: Duration, frames: usize, buffer: usize, sample_rate: u32) -> Duration {
    if !cfg!(target_os = "linux") {
        return reported;
    }
    let waiting = buffer.saturating_sub(frames) as f64 / f64::from(sample_rate.max(1));
    reported.max(Duration::from_secs_f64(waiting))
}

fn out_i16(s: f32) -> i16 {
    (s.clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16
}
fn out_u16(s: f32) -> u16 {
    (((s.clamp(-1.0, 1.0) + 1.0) * 0.5) * f32::from(u16::MAX)) as u16
}
fn out_i32(s: f32) -> i32 {
    (f64::from(s.clamp(-1.0, 1.0)) * f64::from(i32::MAX)) as i32
}
fn out_u32(s: f32) -> u32 {
    (((f64::from(s.clamp(-1.0, 1.0)) + 1.0) * 0.5) * f64::from(u32::MAX)) as u32
}
fn out_f64(s: f32) -> f64 {
    f64::from(s)
}

struct Output<'a, R, F> {
    dev: &'a cpal::Device,
    cfg: cpal::StreamConfig,
    render: R,
    failed: F,
}

impl<R, F> Output<'_, R, F>
where
    R: FnMut(&mut [f32], Duration) + Send + 'static,
    F: FnMut(&str) + Send + 'static,
{
    fn build<T>(self, conv: fn(f32) -> T) -> Result<cpal::Stream, cpal::BuildStreamError>
    where
        T: cpal::SizedSample + Send + 'static,
    {
        let (mut render, mut failed) = (self.render, self.failed);
        let (channels, rate) = (
            usize::from(self.cfg.channels).max(1),
            self.cfg.sample_rate.0,
        );
        let mut priority = ProAudio::default();
        let trouble = priority.trouble();
        let mut scratch = vec![0.0_f32; channels * 16_384];
        // Size of the sound card's buffer: the largest block it ever asked for.
        let mut buffer = 0;
        self.dev.build_output_stream(
            &self.cfg,
            move |data: &mut [T], info: &cpal::OutputCallbackInfo| {
                priority.raise();
                let ts = info.timestamp();
                let reported = ts.playback.duration_since(&ts.callback).unwrap_or_default();
                let frames = data.len() / channels;
                buffer = buffer.max(frames);
                if scratch.len() < data.len() {
                    scratch.resize(data.len(), 0.0);
                }
                let block = &mut scratch[..data.len()];
                render(block, output_latency(reported, frames, buffer, rate));
                for (d, &s) in data.iter_mut().zip(block.iter()) {
                    *d = conv(s);
                }
            },
            move |err| {
                trouble.lower();
                failed(&err.to_string());
            },
            None,
        )
    }
}

/// Open and start an output. `render` fills interleaved samples that are heard after the given
/// time; `failed` hears of trouble, perhaps thousands of times a second.
pub fn open_out_stream(
    dev: &OpenDevice,
    cfg: &cpal::SupportedStreamConfig,
    render: impl FnMut(&mut [f32], Duration) + Send + 'static,
    failed: impl FnMut(&str) + Send + 'static,
) -> Result<Stream, String> {
    // Without ASIO there is only one kind.
    #[allow(clippy::infallible_destructuring_match)]
    let dev = match &dev.kind {
        Kind::System(d) => d,
        #[cfg(all(windows, feature = "asio"))]
        Kind::Asio(_, lease) => return Ok(lease.play(Box::new(render), Box::new(failed))),
    };
    let out = Output {
        dev,
        cfg: cfg.clone().into(),
        render,
        failed,
    };
    let stream = match cfg.sample_format() {
        SampleFormat::F32 => out.build(|s| s),
        SampleFormat::I16 => out.build(out_i16),
        SampleFormat::U16 => out.build(out_u16),
        SampleFormat::I32 => out.build(out_i32),
        SampleFormat::U32 => out.build(out_u32),
        SampleFormat::F64 => out.build(out_f64),
        other => return Err(format!("Unsupported output sample format: {other:?}")),
    }
    .map_err(|e| format!("Failed to open output stream: {e}"))?;
    stream
        .play()
        .map_err(|e| format!("Failed to start output stream: {e}"))?;
    Ok(Box::new(stream))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(target_os = "linux")]
    fn delay_is_worked_out_from_the_buffer_when_the_library_reports_none() {
        let ms = |reported, frames| {
            let d = output_latency(Duration::from_millis(reported), frames, 4_800, 48_000);
            (d.as_secs_f64() * 1000.0).round()
        };
        assert_eq!(ms(0, 4_800), 0.0, "the first block starts an empty buffer");
        assert_eq!(ms(0, 1_200), 75.0);
        assert_eq!(
            ms(0, 1_680),
            65.0,
            "a late, larger block has less waiting before it"
        );
        assert_eq!(
            ms(80, 1_200),
            80.0,
            "a longer reported delay includes the converter"
        );
    }
}
