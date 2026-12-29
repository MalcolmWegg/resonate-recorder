//! BEXT v2 & iXML 2.10 metadata construction helpers for `recorder_bridge`.

use rr_bwf::{
    sanitize_component, BextChunk, IxmlMetadata, SpeedInfo, TrackFunction, TrackInfo, WavFormat,
};

use crate::takes::recorder_bridge::RecordStartParams;
use crate::timecode::tc_clock::{date_time_strings_at, local_utc_offset_secs, parse_frame_rate};

/// Folder/file layout the desktop recorder actually writes (recorded in `project.json`).
pub const DESKTOP_PATH_TEMPLATE: &str = "{ROLL}/{SCENE}_T{TAKE}.WAV";

/// The name of a take's file, without a number behind it and without the ending.
pub fn take_stem(scene: &str, wild_track: bool, take: u32) -> String {
    let scene = sanitize_component(scene);
    let suffix = if wild_track { "_WILD" } else { "" };
    format!("{scene}{suffix}_T{take:02}")
}

/// The take's file name, numbered on if `taken` says that a drive already has it. Both copies
/// get the same name: it is also written inside the file, so they can be compared byte by byte.
pub fn take_file_name(params: &RecordStartParams, taken: impl Fn(&str) -> bool) -> String {
    let stem = take_stem(&params.scene, params.wild_track, params.take);
    std::iter::once(format!("{stem}.WAV"))
        .chain((1u32..).map(|n| format!("{stem}_{n:02}.WAV")))
        .find(|name| !taken(&name.to_uppercase()))
        .unwrap_or_default()
}

/// Frame rate and sample rate as post reads them. Left out, a file claims 23.976 at 48 kHz.
pub fn speed_info(fps: &str, sample_rate: u32) -> SpeedInfo {
    let rate = parse_frame_rate(fps);
    SpeedInfo {
        timecode_rate: rate.ixml_rate_str().to_owned(),
        timecode_flag: Some(rate.ixml_flag_str().to_owned()),
        sample_rate,
    }
}

/// BEXT chunk of a file whose first sample was captured `ago_secs` before now.
pub fn bext_from(ago_secs: f64, time_reference: u64) -> BextChunk {
    let began = time::OffsetDateTime::now_utc() - time::Duration::seconds_f64(ago_secs.max(0.0));
    let (date, time) = date_time_strings_at(began, local_utc_offset_secs());
    BextChunk {
        origination_date: date,
        origination_time: time,
        time_reference,
        ..BextChunk::default()
    }
}

/// The date and time of a file that begins `secs` later than the one `bext` was made for.
pub fn shift_origination(bext: &mut BextChunk, secs: u64) {
    let numbers = |s: &str| -> Vec<u16> { s.split(['-', ':']).flat_map(str::parse).collect() };
    let small = |n: u16| u8::try_from(n).unwrap_or(u8::MAX);
    let (day, at) = (
        numbers(&bext.origination_date),
        numbers(&bext.origination_time),
    );
    let (&[y, mo, d], &[h, mi, s]) = (day.as_slice(), at.as_slice()) else {
        return;
    };
    let month = time::Month::try_from(small(mo));
    let day = month.and_then(|m| time::Date::from_calendar_date(i32::from(y), m, small(d)));
    let at = time::Time::from_hms(small(h), small(mi), small(s));
    let (Ok(day), Ok(at)) = (day, at) else { return };
    let secs = time::Duration::seconds(i64::try_from(secs).unwrap_or(0));
    let Some(later) = day.with_time(at).assume_utc().checked_add(secs) else {
        return;
    };
    let (date, time) = date_time_strings_at(later, 0);
    // The line about the recorder says it as well.
    let words = |date: &str, time: &str| format!("{date},{time}");
    let was = words(&bext.origination_date, &bext.origination_time);
    bext.coding_history = bext.coding_history.replace(&was, &words(&date, &time));
    (bext.origination_date, bext.origination_time) = (date, time);
}

pub fn build_bwf_metadata(
    params: &RecordStartParams,
    sample_rate: u32,
    wav_format: &WavFormat,
) -> (BextChunk, IxmlMetadata) {
    let began =
        time::OffsetDateTime::now_utc() - time::Duration::seconds(i64::from(params.pre_roll_secs));
    let (date_str, time_str) = date_time_strings_at(began, params.utc_offset_secs);
    // TimeReference is set once the exact first-sample position is known
    // (`DiskRecorder::set_start`), see `DesktopEngine::start_record`.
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
    let ixml = IxmlMetadata {
        project: params.project.clone(),
        scene: params.scene.clone(),
        take: format!("{:02}", params.take),
        tape: params.roll.clone(),
        ubits: params.user_bits.clone(),
        wild_track: params.wild_track,
        note: params.notes.clone(),
        speed: speed_info(&params.fps, sample_rate),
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
