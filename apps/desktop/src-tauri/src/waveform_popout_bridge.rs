//! Real WAV peak waveform decoder (`Q87`) and native 2nd-monitor OS Pop-Out window spawner (`Q67`).

use std::path::Path;

use rr_bwf::BwfReader;
use serde::Serialize;
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WaveformBinDto {
    pub amp: f32,
    pub clipped: bool,
}

/// Decode real peak envelope bins from a Poly/Mono BWF WAV on disk using `rr_bwf::BwfReader`.
pub fn compute_wav_waveform_bins(
    file_path: &str,
    bin_count: usize,
) -> Result<Vec<WaveformBinDto>, String> {
    let path = Path::new(file_path);
    if !path.is_file() {
        return Err(format!("WAV file not found: {file_path}"));
    }
    let bins = bin_count.clamp(16, 256);
    let mut reader = BwfReader::open(path).map_err(|e| format!("open BWF: {e}"))?;
    let channels = usize::from(reader.metadata().format.channels.max(1));
    let total_frames = reader.metadata().frame_count.max(1) as usize;
    let frames_per_bin = (total_frames / bins).max(1);

    let mut out = Vec::with_capacity(bins);
    let mut chunk_buf: Vec<f32> = Vec::with_capacity(frames_per_bin.min(4096) * channels);

    for _ in 0..bins {
        let mut remaining = frames_per_bin;
        let mut peak: f32 = 0.0;
        while remaining > 0 {
            let step = remaining.min(4096);
            chunk_buf.clear();
            let got = reader
                .read_frames_f32(step, &mut chunk_buf)
                .map_err(|e| format!("read BWF frames: {e}"))?;
            if got == 0 {
                break;
            }
            for &s in &chunk_buf {
                let a = s.abs();
                if a > peak {
                    peak = a;
                }
            }
            remaining = remaining.saturating_sub(got);
        }
        let clamped = peak.clamp(0.0, 1.0);
        out.push(WaveformBinDto {
            amp: clamped,
            clipped: clamped >= 0.99,
        });
    }
    Ok(out)
}

#[tauri::command]
pub fn read_take_waveform(
    file_path: String,
    bins: Option<usize>,
) -> Result<Vec<WaveformBinDto>, String> {
    compute_wav_waveform_bins(&file_path, bins.unwrap_or(48))
}

#[tauri::command]
pub async fn open_popout_window(
    app: AppHandle,
    label: String,
    title: String,
    view: String,
) -> Result<bool, String> {
    if let Some(existing) = app.get_webview_window(&label) {
        let _ = existing.set_focus();
        return Ok(true);
    }
    let url = WebviewUrl::App(format!("index.html?popout={view}").into());
    WebviewWindowBuilder::new(&app, &label, url)
        .title(&title)
        .inner_size(920.0, 760.0)
        .resizable(true)
        .build()
        .map_err(|e| format!("spawn popout window {label}: {e}"))?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rr_bwf::{BextChunk, BwfWriter, IxmlMetadata, SampleFormat, WavFormat, WriterConfig};
    use std::fs;

    #[test]
    fn decodes_real_bwf_peaks_and_detects_clip() {
        let dir = std::env::temp_dir().join(format!("rr-wf-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("mkdir");
        let wav = dir.join("wf.wav");

        let fmt = WavFormat::new(1, 48_000, SampleFormat::Pcm24).expect("fmt");
        let cfg = WriterConfig::new(fmt, BextChunk::default(), IxmlMetadata::default());
        let mut w = BwfWriter::create(&wav, cfg).expect("create");
        let mut samples = vec![0.25_f32; 4800];
        samples[100] = 0.999_f32; // clip spike in first bin
        w.write_interleaved_f32(&samples).expect("write");
        w.finalize().expect("finalize");

        let bins = compute_wav_waveform_bins(wav.to_str().expect("str"), 24).expect("bins");
        assert_eq!(bins.len(), 24);
        assert!(bins[0].clipped);
        assert!(bins[1].amp > 0.2 && bins[1].amp < 0.35);

        let _ = fs::remove_dir_all(&dir);
    }
}
