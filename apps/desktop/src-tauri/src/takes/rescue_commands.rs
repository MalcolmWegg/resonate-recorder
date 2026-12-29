//! Rescue of a missed take, also behind the Time-Machine button. The sound is copied without
//! the engine lock: it can be gigabytes, and REC, STOP, meters and timecode must not wait.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use tauri::State;

use crate::cart::commands::SharedEngine;
use crate::cart::engine_bridge::DesktopEngine;
use crate::cart::types::{FullStateDto, TakeDto};
use crate::takes::always_record_rescue::{
    rescue_last_secs_to_roll, rescue_timecode_range_to_roll, RamTail,
};
use crate::takes::persistence_bridge::persist_take_and_manifest;

/// Seconds the live RAM ring can hold.
const RAM_SECS: u32 = 60;

pub enum Ask {
    /// The last seconds.
    Last(u32),
    /// Timecode in and out.
    Range(String, String),
}

pub fn run(shared: &Mutex<DesktopEngine>, ask: &Ask) -> Result<TakeDto, String> {
    let lock = || shared.lock().map_err(|_| "engine lock poisoned".to_owned());
    let (state, folder, tape, ram, ram_end) = {
        let mut g = lock()?;
        let (samples, channels, rate, end) = match ask {
            Ask::Last(secs) if g.audio.live_active => {
                g.audio.live_dsp.snapshot_tail((*secs).min(RAM_SECS))
            }
            _ => (Vec::new(), 2, g.state.sample_rate, 0),
        };
        let ram_end = g.capture_time_reference(end);
        (
            g.state.clone(),
            PathBuf::from(g.recorder_primary_dir()),
            g.always_record.config.clone(),
            (samples, channels, rate),
            ram_end,
        )
    };
    let take = match ask {
        Ask::Last(secs) => {
            let target = if tape.enabled {
                tape.target_dir.as_str()
            } else {
                ""
            };
            let ram = RamTail {
                samples: &ram.0,
                channels: ram.1,
                sample_rate: ram.2,
                end_time_reference: ram_end,
            };
            rescue_last_secs_to_roll(target, *secs, ram, &state, &folder)?
        }
        Ask::Range(tc_in, tc_out) => {
            rescue_timecode_range_to_roll(&tape.target_dir, tc_in, tc_out, &state, &folder)?
        }
    };

    let mut g = lock()?;
    list(&mut g, &take, state, &folder);
    Ok(take)
}

fn list(g: &mut DesktopEngine, take: &TakeDto, mut then: FullStateDto, folder: &Path) {
    if Path::new(&g.recorder_primary_dir()) != folder {
        // Another folder was chosen meanwhile. The take belongs to the show it was written into.
        if then.take == take.take && then.scene == take.scene {
            then.take = then.take.saturating_add(1);
        }
        persist_take_and_manifest(take, &then, folder);
        return;
    }
    // The rescued take used this number, so the next roll must not. A take that is rolling has
    // the number already and counts on by itself when it stops.
    if !g.is_recording() && g.state.take == take.take && g.state.scene == take.scene {
        g.state.take = g.state.take.saturating_add(1);
    }
    persist_take_and_manifest(take, &g.state, folder);
    g.state.takes.insert(0, take.clone());
    g.bump_state_rev();
}

async fn in_background(shared: Arc<Mutex<DesktopEngine>>, ask: Ask) -> Result<TakeDto, String> {
    tauri::async_runtime::spawn_blocking(move || run(&shared, &ask))
        .await
        .map_err(|e| format!("rescue join error: {e}"))?
}

#[tauri::command]
pub async fn rescue_missed_take(
    engine: State<'_, SharedEngine>,
    duration_secs: Option<u32>,
) -> Result<TakeDto, String> {
    let secs = duration_secs.unwrap_or(180).clamp(10, 600);
    in_background(Arc::clone(&engine.0), Ask::Last(secs)).await
}

#[tauri::command]
pub async fn rescue_missed_take_by_tc(
    engine: State<'_, SharedEngine>,
    tc_in: String,
    tc_out: String,
) -> Result<TakeDto, String> {
    in_background(Arc::clone(&engine.0), Ask::Range(tc_in, tc_out)).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use rr_bwf::{BextChunk, BwfWriter, IxmlMetadata, SampleFormat, WavFormat, WriterConfig};

    #[test]
    fn a_rescue_that_ends_in_another_folder_stays_with_its_show() {
        let base = std::env::temp_dir().join(format!("rr-rescue-moved-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (old, new) = (base.join("old"), base.join("new"));
        let mut e = DesktopEngine::new();
        let folder = |p: &Path| p.display().to_string();
        e.set_storage_paths(folder(&old), None).expect("old");
        (e.state.scene, e.state.take) = ("12".into(), 5);
        let then = e.state.clone();
        e.set_storage_paths(folder(&new), None).expect("new");
        e.state.scene = "99".into();
        let mut take = crate::cart::seed::test_take();
        (take.scene, take.take) = ("12".into(), 5);
        list(&mut e, &take, then, &old);
        assert!(e.state.takes.is_empty(), "it is not in this show");
        e.set_storage_paths(folder(&old), None).expect("back");
        let s = &e.state;
        assert_eq!((s.scene.as_str(), s.take, s.takes.len()), ("12", 6, 1));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_rescue_while_rolling_leaves_the_rolling_take_its_number() {
        let base = std::env::temp_dir().join(format!("rr-rescue-cmd-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let mut e = DesktopEngine::new();
        e.allow_offline_record = true;
        e.set_storage_paths(base.join("main").display().to_string(), None)
            .expect("folder");
        e.always_record.config.enabled = true;
        e.always_record.config.target_dir = base.display().to_string();
        let fmt = WavFormat::new(2, 48_000, SampleFormat::Pcm24).expect("fmt");
        let bext = BextChunk {
            time_reference: 1_000_000,
            ..BextChunk::default()
        };
        let cfg = WriterConfig::new(fmt, bext, IxmlMetadata::default());
        let mut tape =
            BwfWriter::create(base.join("_AlwaysRecord/AR_1000.WAV"), cfg).expect("tape");
        tape.write_interleaved_f32(&vec![0.1; 96_000]).expect("w");
        tape.finalize().expect("done");

        e.state.take = 3;
        e.start_record().expect("roll");
        let shared = Mutex::new(e);
        let rescued = run(&shared, &Ask::Last(10)).expect("rescue");
        let mut e = shared.into_inner().expect("engine");
        e.stop_record().expect("stop");
        let rolled = &e.state.takes[0];
        assert_eq!(rolled.take, 3, "the number its file has");
        assert!(rolled.filename.contains("_T03"), "{}", rolled.filename);
        assert_eq!(e.state.take, 4, "no number is skipped");
        assert!(e.state.takes.iter().any(|t| t.id == rescued.id));

        // Not rolling: the next take gets a number of its own.
        let shared = Mutex::new(e);
        run(&shared, &Ask::Last(10)).expect("rescue");
        assert_eq!(shared.into_inner().expect("engine").state.take, 5);
        let _ = std::fs::remove_dir_all(&base);
    }
}
