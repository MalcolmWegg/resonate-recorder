//! BEXT v2 & iXML 2.10 metadata construction helpers for `recorder_bridge`.

use std::path::{Path, PathBuf};

use rr_bwf::{
    resolve_collision, sanitize_component, BextChunk, IxmlMetadata, SpeedInfo, TrackFunction,
    TrackInfo, WavFormat,
};

use crate::recorder_bridge::RecordStartParams;
use crate::tc_clock::{local_date_time_strings, parse_frame_rate};

/// Folder/file layout the desktop recorder actually writes (recorded in `project.json`).
pub const DESKTOP_PATH_TEMPLATE: &str = "{ROLL}/{SCENE}_T{TAKE}.WAV";

pub fn build_roll_take_path(base_dir: &Path, params: &RecordStartParams) -> PathBuf {
    let roll = sanitize_component(&params.roll);
    let scene = sanitize_component(&params.scene);
    let suffix = if params.wild_track { "_WILD" } else { "" };
    resolve_collision(
        &base_dir
            .join(roll)
            .join(format!("{scene}{suffix}_T{:02}.WAV", params.take)),
    )
}

pub fn build_bwf_metadata(
    params: &RecordStartParams,
    sample_rate: u32,
    wav_format: &WavFormat,
) -> (BextChunk, IxmlMetadata) {
    let (date_str, time_str) = local_date_time_strings(params.utc_offset_secs);
    // TimeReference is set once the exact first-sample position is known
    // (`DiskRecorder::set_time_reference`), see `DesktopEngine::start_record`.
    let mut bext = BextChunk {
        origination_date: date_str,
        origination_time: time_str,
        time_reference: 0,
        ..BextChunk::default()
    };
    let line = BextChunk::format_coding_history_line(
        wav_format.sample_format,
        sample_rate,
        wav_format.channels,
        "Resonate Recorder",
        &bext.origination_date,
        &bext.origination_time,
        1,
        &utc_offset_label(params.utc_offset_secs),
        None,
    );
    bext.append_coding_history(&line);

    let tracks = params
        .armed_tracks
        .iter()
        .enumerate()
        .map(|(idx, (ch_num, name, role, _))| TrackInfo {
            channel_index: *ch_num,
            interleave_index: (idx + 1) as u16,
            name: name.clone(),
            function: TrackFunction::parse(role),
        })
        .collect();
    let rate = parse_frame_rate(&params.fps);
    let (num, den) = rate.rational_fps();
    let flag = if rate.is_drop_frame() { "DF" } else { "NDF" };
    let ixml = IxmlMetadata {
        project: params.project.clone(),
        scene: params.scene.clone(),
        take: format!("{:02}", params.take),
        tape: params.roll.clone(),
        ubits: params.user_bits.clone(),
        wild_track: params.wild_track,
        note: params.notes.clone(),
        speed: SpeedInfo {
            timecode_rate: format!("{num}/{den}"),
            timecode_flag: Some(flag.to_owned()),
            sample_rate,
        },
        tracks,
        ..IxmlMetadata::default()
    };
    (bext, ixml)
}

/// `UTC+HH:MM` / `UTC-HH:MM` label for the BEXT coding history.
fn utc_offset_label(offset_secs: i64) -> String {
    let sign = if offset_secs < 0 { '-' } else { '+' };
    let a = offset_secs.unsigned_abs();
    format!("UTC{sign}{:02}:{:02}", a / 3600, (a % 3600) / 60)
}
