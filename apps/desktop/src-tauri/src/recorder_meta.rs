//! BEXT v2 & iXML 2.10 metadata construction helpers for `recorder_bridge`.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use rr_bwf::{
    resolve_collision, sanitize_component, BextChunk, IxmlMetadata, SpeedInfo, TrackFunction,
    TrackInfo, WavFormat,
};

use crate::recorder_bridge::RecordStartParams;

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
    let (date_str, time_str) = current_utc_date_time();
    let mut bext = BextChunk {
        origination_date: date_str,
        origination_time: time_str,
        time_reference: parse_tc_to_samples(&params.tc_start, sample_rate),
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
        "UTC",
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
    let (rate_str, flag) = match params.fps.trim() {
        "24" => ("24/1", "NDF"),
        "25" => ("25/1", "NDF"),
        "29.97 DF" => ("30000/1001", "DF"),
        "29.97 NDF" => ("30000/1001", "NDF"),
        "30" => ("30/1", "NDF"),
        _ => ("24000/1001", "NDF"),
    };
    let ixml = IxmlMetadata {
        project: params.project.clone(),
        scene: params.scene.clone(),
        take: format!("{:02}", params.take),
        tape: params.roll.clone(),
        wild_track: params.wild_track,
        note: params.notes.clone(),
        speed: SpeedInfo {
            timecode_rate: rate_str.to_owned(),
            timecode_flag: Some(flag.to_owned()),
            sample_rate,
        },
        tracks,
        ..IxmlMetadata::default()
    };
    (bext, ixml)
}

fn parse_tc_to_samples(tc: &str, sample_rate: u32) -> u64 {
    let parts: Vec<u64> = tc
        .split([':', ';'])
        .filter_map(|p| p.parse().ok())
        .collect();
    if parts.len() >= 3 {
        (parts[0] * 3600 + parts[1] * 60 + parts[2]).saturating_mul(u64::from(sample_rate))
    } else {
        0
    }
}

fn current_utc_date_time() -> (String, String) {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let (days, rem) = ((secs / 86_400) as i64, secs % 86_400);
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe as i64 + era * 400 + i64::from(m <= 2);
    (
        format!("{year:04}-{m:02}-{d:02}"),
        format!("{:02}:{:02}:{:02}", rem / 3600, (rem % 3600) / 60, rem % 60),
    )
}
