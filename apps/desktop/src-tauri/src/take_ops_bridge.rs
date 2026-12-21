//! Native Rust bridge for track rename/routing, in-place BWF/iXML re-tagging,
//! safe take archival (`_DeletedTakes/`), and OS folder picker (`Q79`, `Q86`, `Q95`, `Q104`, `Q110`).

use std::fs;
use std::path::Path;
use std::process::Command;

use rr_bwf::{read_metadata, resolve_collision, retag_file, RetagMode, RetagUpdate};
use serde::Deserialize;

use crate::types::{FullStateDto, TakeDto, UiTransportState};

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RetagTakeReq {
    pub take_id: String,
    pub scene: Option<String>,
    pub take: Option<u32>,
    pub circled: Option<bool>,
    pub wild_track: Option<bool>,
    pub false_take: Option<bool>,
    pub notes: Option<String>,
}

pub fn set_track_name_state(
    state: &mut FullStateDto,
    index: usize,
    name: String,
) -> Result<(), String> {
    let track = state
        .tracks
        .get_mut(index)
        .ok_or_else(|| format!("track index {index} out of range"))?;
    track.name = name;
    Ok(())
}

pub fn set_track_input_state(
    state: &mut FullStateDto,
    index: usize,
    input_source: Option<usize>,
) -> Result<(), String> {
    if state.transport == UiTransportState::Recording {
        return Err("Cannot change I/O routing while recording".into());
    }
    let track = state
        .tracks
        .get_mut(index)
        .ok_or_else(|| format!("track index {index} out of range"))?;
    track.input_source = input_source;
    Ok(())
}

pub fn retag_take_on_disk(state: &mut FullStateDto, req: RetagTakeReq) -> Result<String, String> {
    if state.transport == UiTransportState::Recording {
        return Err("Deferred: cannot rewrite BWF header while recording".into());
    }
    let take = state
        .takes
        .iter_mut()
        .find(|t| t.id == req.take_id)
        .ok_or_else(|| format!("take {} not found", req.take_id))?;

    if let Some(scene) = req.scene {
        take.scene = scene;
    }
    if let Some(num) = req.take {
        take.take = num;
    }
    if let Some(circled) = req.circled {
        take.circled = circled;
        if circled {
            take.false_take = false;
        }
    }
    if let Some(wild) = req.wild_track {
        take.wild_track = wild;
    }
    if let Some(false_take) = req.false_take {
        take.false_take = false_take;
    }
    if let Some(notes) = req.notes {
        take.notes = notes;
    }

    let Some(file_path) = take.file_path.clone() else {
        return Ok("Updated take metadata in session log".into());
    };
    let path = Path::new(&file_path);
    if !path.is_file() {
        return Ok("Updated take metadata in session log (file not on disk)".into());
    }
    let mode_str = write_take_tags(path, take)?;
    // Keep the mirror copy identical (metadata edits must reach both drives).
    let mut mirror_note = String::new();
    if let Some(bp) = take.backup_path.clone() {
        let bpath = Path::new(&bp);
        if bpath.is_file() {
            write_take_tags(bpath, take).map_err(|e| format!("backup copy: {e}"))?;
            mirror_note = " + backup".into();
        }
    }
    Ok(format!(
        "Re-tagged {}{mirror_note} ({mode_str})",
        take.filename
    ))
}

/// Rewrite one file's iXML/BEXT from the take's slate fields.
fn write_take_tags(path: &Path, take: &TakeDto) -> Result<&'static str, String> {
    let existing = read_metadata(path).map_err(|e| format!("read BWF metadata: {e}"))?;
    let mut ixml = existing.ixml.unwrap_or_default();
    ixml.scene = take.scene.clone();
    ixml.take = format!("{:02}", take.take);
    ixml.circled = take.circled;
    ixml.wild_track = take.wild_track;
    ixml.note = take.notes.clone();

    let mode = retag_file(
        path,
        RetagUpdate {
            bext: existing.bext.unwrap_or_default(),
            ixml,
            cues: None,
            sync_sound_devices_description: true,
        },
    )
    .map_err(|e| format!("BWF re-tag failed: {e}"))?;

    Ok(match mode {
        RetagMode::InPlace => "in-place JUNK fast-path",
        RetagMode::AtomicRewrite => "atomic rewrite",
    })
}

pub fn trash_take_on_disk(state: &mut FullStateDto, take_id: &str) -> Result<String, String> {
    if state.transport == UiTransportState::Recording {
        return Err("Cannot delete takes while recording".into());
    }
    let pos = state
        .takes
        .iter()
        .position(|t| t.id == take_id)
        .ok_or_else(|| format!("take {take_id} not found"))?;
    let removed = state.takes.remove(pos);

    if let Some(file_path) = removed.file_path {
        let src = Path::new(&file_path);
        if src.is_file() {
            let parent = src.parent().unwrap_or_else(|| Path::new("."));
            let trash_dir = parent.join("_DeletedTakes");
            fs::create_dir_all(&trash_dir)
                .map_err(|e| format!("create _DeletedTakes folder: {e}"))?;
            let fname = src
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| removed.filename.clone());
            let dst = resolve_collision(&trash_dir.join(fname));
            fs::rename(src, &dst).map_err(|e| format!("archive take to _DeletedTakes: {e}"))?;
            return Ok(format!("Moved {} to _DeletedTakes/", removed.filename));
        }
    }
    Ok(format!("Removed {} from session log", removed.filename))
}

#[cfg(target_os = "windows")]
pub fn pick_folder_native(title: &str) -> Result<Option<String>, String> {
    let safe_title = title.replace("'", "''");
    let script = format!(
        "Add-Type -AssemblyName System.Windows.Forms;          $d = New-Object System.Windows.Forms.FolderBrowserDialog;          $d.Description = '{safe_title}';          $d.UseDescriptionForTitle = $true;          $f = New-Object System.Windows.Forms.Form; $f.TopMost = $true; if ($d.ShowDialog($f) -eq [System.Windows.Forms.DialogResult]::OK) {{ [Console]::Out.Write($d.SelectedPath) }}"
    );
    let output = Command::new("powershell")
        .args(["-NoProfile", "-STA", "-Command", &script])
        .output()
        .map_err(|e| format!("launch Windows folder dialog: {e}"))?;
    let picked = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if picked.is_empty() {
        Ok(None)
    } else {
        Ok(Some(picked))
    }
}

#[cfg(target_os = "macos")]
pub fn pick_folder_native(title: &str) -> Result<Option<String>, String> {
    let safe = title.replace('\"', "\\\"");
    let script = format!("POSIX path of (choose folder with prompt \"{safe}\")");
    let output = Command::new("osascript")
        .args(["-e", &script])
        .output()
        .map_err(|e| format!("launch macOS folder dialog: {e}"))?;
    if !output.status.success() {
        return Ok(None);
    }
    let picked = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    Ok((!picked.is_empty()).then_some(picked))
}

#[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
pub fn pick_folder_native(title: &str) -> Result<Option<String>, String> {
    if let Ok(out) = Command::new("zenity")
        .args(["--file-selection", "--directory", "--title", title])
        .output()
    {
        if out.status.success() {
            let picked = String::from_utf8_lossy(&out.stdout).trim().to_owned();
            return Ok((!picked.is_empty()).then_some(picked));
        }
    }
    if let Ok(out) = Command::new("kdialog")
        .args(["--getexistingdirectory", ".", "--title", title])
        .output()
    {
        if out.status.success() {
            let picked = String::from_utf8_lossy(&out.stdout).trim().to_owned();
            return Ok((!picked.is_empty()).then_some(picked));
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine_bridge::DesktopEngine;
    use rr_bwf::{BextChunk, BwfWriter, IxmlMetadata, SampleFormat, WavFormat, WriterConfig};

    #[test]
    fn retag_and_trash_operate_safely_on_real_bwf_wav() {
        let dir = std::env::temp_dir().join(format!("rr-take-ops-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("mkdir");
        let wav_path = dir.join("12A_T01.WAV");

        let fmt = WavFormat::new(2, 48_000, SampleFormat::Pcm24).expect("fmt");
        let cfg = WriterConfig::new(fmt, BextChunk::default(), IxmlMetadata::default());
        let mut writer = BwfWriter::create(&wav_path, cfg).expect("create wav");
        writer.write_interleaved_f32(&[0.0; 256]).expect("write");
        writer.finalize().expect("finalize");

        let mut engine = DesktopEngine::new();
        engine.state.takes.insert(0, crate::seed::test_take());
        engine.state.takes[0].file_path = Some(wav_path.to_string_lossy().into_owned());
        let tid = engine.state.takes[0].id.clone();

        let msg = retag_take_on_disk(
            &mut engine.state,
            RetagTakeReq {
                take_id: tid.clone(),
                scene: Some("99Z".into()),
                take: Some(7),
                circled: Some(true),
                wild_track: Some(false),
                false_take: Some(false),
                notes: Some("Clean alt".into()),
            },
        )
        .expect("retag");
        assert!(msg.contains("Re-tagged"));

        let meta = read_metadata(&wav_path).expect("read back");
        let ixml = meta.ixml.expect("ixml");
        assert_eq!(ixml.scene, "99Z");
        assert_eq!(ixml.take, "07");
        assert!(ixml.circled);
        assert_eq!(ixml.note, "Clean alt");

        let trash_msg = trash_take_on_disk(&mut engine.state, &tid).expect("trash");
        assert!(trash_msg.contains("_DeletedTakes"));
        assert!(!wav_path.exists());
        assert!(dir.join("_DeletedTakes").join("12A_T01.WAV").is_file());

        let _ = fs::remove_dir_all(&dir);
    }
}
