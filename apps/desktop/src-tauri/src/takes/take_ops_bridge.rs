//! Native Rust bridge for track rename/routing, in-place BWF/iXML re-tagging,
//! safe take archival (`_DeletedTakes/`), and OS folder picker (`Q79`, `Q86`, `Q95`, `Q104`, `Q110`).

use std::fs;
use std::path::Path;
use std::process::Command;

use rr_bwf::{read_metadata, resolve_collision, retag_file, IxmlMetadata, RetagUpdate};
use serde::Deserialize;

use crate::cart::types::{FullStateDto, TakeDto, UiTransportState};
use crate::script::transcribe_queue::sidecar_path;
use crate::takes::recorder_meta::take_stem;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RetagTakeReq {
    pub take_id: String,
    pub scene: Option<String>,
    pub take: Option<u32>,
    #[serde(default)]
    pub roll: Option<String>,
    /// One for each track, in their order.
    #[serde(default)]
    pub track_names: Option<Vec<String>>,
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

/// Change a take in the take list, also while the next one rolls. The files follow in the
/// background (`take_verify::spawn_retag`).
pub fn edit_take(state: &mut FullStateDto, req: RetagTakeReq) -> Result<TakeDto, String> {
    let take = state
        .takes
        .iter_mut()
        .find(|t| t.id == req.take_id)
        .ok_or_else(|| format!("take {} not found", req.take_id))?;
    let stem = |t: &TakeDto| take_stem(&t.scene, t.wild_track, t.take);
    let was = stem(take);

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
        if false_take {
            take.circled = false;
        }
    }
    if let Some(notes) = req.notes {
        take.notes = notes;
    }
    if let Some(roll) = req.roll {
        take.roll = roll;
    }
    if let Some(names) = req.track_names {
        take.track_names = names;
    }
    let is = stem(take);
    if is != was {
        take.new_name = renamed(take, &was, &is);
    }
    take.edit_owed = true;
    Ok(take.clone())
}

/// What the files will be called when the take is no longer `was` but `is`. What a rescue put
/// behind the name stays. `None` = the file never had the name of its take, and keeps its own.
fn renamed(take: &TakeDto, was: &str, is: &str) -> Option<String> {
    let file = Path::new(&take.filename).file_stem()?.to_string_lossy();
    let now = take.new_name.clone().unwrap_or(file.into_owned());
    let behind = now.strip_prefix(was)?;
    let number = |s: &str| s.starts_with('_') && s[1..].bytes().all(|b| b.is_ascii_digit());
    match behind {
        s if s.is_empty() || number(s) => Some(is.to_owned()),
        s if s.starts_with('_') => Some(format!("{is}{s}")),
        _ => None,
    }
}

/// True if nothing was edited between the two.
pub fn same_words(a: &TakeDto, b: &TakeDto) -> bool {
    let words = |t: &TakeDto| {
        let flags = (t.circled, t.wild_track, t.false_take);
        let (scene, roll, notes) = (t.scene.clone(), t.roll.clone(), t.notes.clone());
        (scene, t.take, roll, flags, notes, t.track_names.clone())
    };
    words(a) == words(b)
}

/// Bring the tags inside a take's files (main and backup copy) in line with the take list.
/// `Ok(false)` = they already were.
pub fn write_take_files(take: &TakeDto) -> Result<bool, String> {
    let on_disk = |p: &Option<String>| {
        let p = Path::new(p.as_deref()?).to_path_buf();
        p.is_file().then_some(p)
    };
    let Some(main) = on_disk(&take.file_path) else {
        return Ok(false);
    };
    let (mut changed, uid) = write_take_tags(&main, take, None)?;
    if let Some(copy) = on_disk(&take.backup_path) {
        let (c, _) = write_take_tags(&copy, take, Some(&uid))
            .map_err(|e| format!("backup copy {}: {e}", copy.display()))?;
        changed |= c;
    }
    Ok(changed)
}

/// True if both files are copies of one recording. A swapped backup drive may hold another one
/// under the same name.
fn same_recording(main: &Path, copy: &Path) -> bool {
    let uid = |p: &Path| read_metadata(p).ok()?.ixml.map(|x| x.file_uid);
    uid(main).is_some_and(|id| uid(copy) == Some(id))
}

/// The tags the file should have by the take list (`None` = it has them).
fn wanted_tags(old: &IxmlMetadata, take: &TakeDto) -> Option<IxmlMetadata> {
    let mut ixml = old.clone();
    ixml.scene = take.scene.clone();
    ixml.take = format!("{:02}", take.take);
    ixml.tape = take.roll.clone();
    ixml.circled = take.circled;
    ixml.wild_track = take.wild_track;
    ixml.false_take = take.false_take;
    ixml.note = take.notes.clone();
    // Renamed during the take: the file was begun with the old names.
    if take.track_names.len() == ixml.tracks.len() {
        for (track, name) in ixml.tracks.iter_mut().zip(&take.track_names) {
            track.name.clone_from(name);
        }
    }
    (ixml != *old).then_some(ixml)
}

/// True if the main file does not say what the take list says.
pub fn tags_are_behind(take: &TakeDto) -> bool {
    let Some(path) = take.file_path.as_deref() else {
        return false;
    };
    let meta = read_metadata(path).ok();
    meta.is_some_and(|m| wanted_tags(&m.ixml.unwrap_or_default(), take).is_some())
}

/// Rewrite one file's iXML/BEXT from the take list, if anything differs. `twin_of` = the file
/// ID it must have: a swapped backup drive may hold another recording under the same name.
/// The file says inside what it is called. A long text is cut off in the middle.
fn has_old_name(description: &str, path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let inside = |line: &str| {
        line.strip_prefix("sFILENAME=")
            .map(|n| !name.starts_with(n))
    };
    description.lines().find_map(inside).unwrap_or(false)
}

fn write_take_tags(
    path: &Path,
    take: &TakeDto,
    twin_of: Option<&str>,
) -> Result<(bool, String), String> {
    let existing = read_metadata(path).map_err(|e| format!("read BWF metadata: {e}"))?;
    let old = existing.ixml.unwrap_or_default();
    let uid = old.file_uid.clone();
    if twin_of.is_some_and(|other| other != uid) {
        return Err("it is another recording of the same name and was left alone".into());
    }
    let bext = existing.bext.unwrap_or_default();
    let ixml = match wanted_tags(&old, take) {
        Some(tags) => tags,
        None if has_old_name(&bext.description, path) => old,
        None => return Ok((false, uid)),
    };
    retag_file(
        path,
        RetagUpdate {
            bext,
            ixml,
            cues: None,
            sync_sound_devices_description: true,
        },
    )
    .map_err(|e| format!("BWF re-tag failed: {e}"))?;
    Ok((true, uid))
}

/// Move a file into `_DeletedTakes/` beside it. Nothing is ever deleted.
fn archive(src: &Path) -> Result<(), String> {
    let trash_dir = src
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("_DeletedTakes");
    fs::create_dir_all(&trash_dir).map_err(|e| format!("create _DeletedTakes folder: {e}"))?;
    let dst = resolve_collision(&trash_dir.join(src.file_name().unwrap_or_default()));
    fs::rename(src, &dst).map_err(|e| format!("archive take to _DeletedTakes: {e}"))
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
    let Some(take) = state.takes.get(pos).cloned() else {
        return Err(format!("take {take_id} not found"));
    };
    // Both copies, and the row only goes when the main file has gone.
    let on_disk = |p: &Option<String>| p.as_deref().is_some_and(|p| Path::new(p).is_file());
    let name = &take.filename;
    let mut msg = format!("Removed {name} from session log");
    let main = take
        .file_path
        .as_deref()
        .filter(|_| on_disk(&take.file_path));
    let copy = take
        .backup_path
        .as_deref()
        .filter(|_| on_disk(&take.backup_path));
    let twins = match (main, copy) {
        (Some(m), Some(c)) => same_recording(Path::new(m), Path::new(c)),
        _ => false,
    };
    if let Some(main) = main {
        archive(Path::new(main))?;
        msg = format!("Moved {name} to _DeletedTakes/");
        // Or the next take of this name would show these words.
        let words = sidecar_path(Path::new(main));
        if words.is_file() {
            if let Err(e) = archive(&words) {
                msg.push_str(&format!(". Its transcript is still there: {e}"));
            }
        }
    }
    if let Some(copy) = copy {
        let done = if twins {
            archive(Path::new(copy))
        } else {
            Err("it could not be told that it is the same recording".to_owned())
        };
        if let Err(e) = done {
            msg.push_str(&format!(". The backup copy is still there: {e}"));
        }
    }
    state.takes.remove(pos);
    Ok(msg)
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
#[path = "take_edit_tests.rs"]
mod edit_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cart::engine_bridge::DesktopEngine;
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
        engine.state.takes.insert(0, crate::cart::seed::test_take());
        engine.state.takes[0].file_path = Some(wav_path.to_string_lossy().into_owned());
        let tid = engine.state.takes[0].id.clone();

        let edited = edit_take(
            &mut engine.state,
            RetagTakeReq {
                take_id: tid.clone(),
                scene: Some("99Z".into()),
                take: Some(7),
                circled: Some(true),
                wild_track: Some(false),
                false_take: Some(false),
                notes: Some("Clean alt".into()),
                ..RetagTakeReq::default()
            },
        )
        .expect("edit");
        assert!(write_take_files(&edited).expect("retag"));

        let meta = read_metadata(&wav_path).expect("read back");
        let ixml = meta.ixml.expect("ixml");
        assert_eq!(ixml.scene, "99Z");
        assert_eq!(ixml.take, "07");
        assert!(ixml.circled);
        assert_eq!(ixml.note, "Clean alt");

        let words = sidecar_path(&wav_path);
        fs::write(&words, "{}").expect("transcript");
        let trash_msg = trash_take_on_disk(&mut engine.state, &tid).expect("trash");
        assert!(trash_msg.contains("_DeletedTakes"));
        assert!(!wav_path.exists());
        assert!(!words.exists(), "the next 12A take 1 has its own words");
        assert!(dir.join("_DeletedTakes").join("12A_T01.WAV").is_file());

        let _ = fs::remove_dir_all(&dir);
    }
}
