//! REC: one new file per drive, under a name that is free on both.

use super::health::RecorderStatus;
use super::{
    ActiveRecording, DiskRecorder, RecordStartParams, BACKUP_PATIENCE, NAMES_TO_TRY,
    ONLY_DRIVE_PATIENCE, START_PATIENCE,
};
use crate::takes::drive_writer::{
    ChannelMap, DriveStatus, DriveWriter, NotOpened, OpeningDrive, TakeFeed,
};
use crate::takes::recorder_meta::{build_bwf_metadata, take_file_name};
use crate::timecode::tc_clock::{parse_frame_rate, tc_day_samples};
use rr_bwf::{sanitize_component, CueChunk, SampleFormat, WavFormat, WriterConfig};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

/// The names a drive has, and the drive.
pub(super) type Asked = Result<(HashSet<String>, OpeningDrive), String>;

/// Open a new file on every drive that answers, under one name that no drive has yet. The lists
/// of names can be wrong (another program, another way to write an accent), so a drive that finds
/// a file of that name after all makes both take the next one. Nothing is ever overwritten.
pub(super) fn open_both(
    params: &RecordStartParams,
    main: Asked,
    backup: Option<Asked>,
    until_main: Instant,
    soon: Instant,
) -> (
    String,
    Result<DriveWriter, String>,
    Option<Result<DriveWriter, String>>,
) {
    let mut taken = HashSet::new();
    let mut known = |asked: Asked| {
        asked.map(|(names, drive)| {
            taken.extend(names);
            drive
        })
    };
    let mut main = known(main);
    let mut backup = backup.map(&mut known);
    let mut tries = 0;
    loop {
        let name = take_file_name(params, |n| taken.contains(n));
        for d in main.iter().chain(backup.iter().flatten()) {
            d.open(&name);
        }
        let main_is = main.as_ref().ok().map(|d| d.opened(until_main));
        let until = soon.max(Instant::now() + BACKUP_PATIENCE);
        let backup_is = backup.iter().flatten().next().map(|d| d.opened(until));

        tries += 1;
        let refused = |r: &Option<_>| matches!(r, Some(Err(NotOpened::NameTaken(_))));
        let again = (refused(&main_is) || refused(&backup_is))
            && tries < NAMES_TO_TRY
            && Instant::now() < until_main;
        let still_in = |d: Result<OpeningDrive, String>, is: Option<Result<(), NotOpened>>| {
            let d = d?;
            match is {
                Some(Err(NotOpened::NameTaken(_))) if again => Ok(d),
                Some(Err(NotOpened::NameTaken(e) | NotOpened::Failed(e))) => Err(e),
                _ => Ok(d),
            }
        };
        main = still_in(main, main_is);
        backup = backup.map(|d| still_in(d, backup_is));
        if !again {
            let main = main.map(|d| d.keep(&name));
            let backup = backup.map(|d| d.map(|d| d.keep(&name)));
            return (name, main, backup);
        }
        taken.insert(name.to_uppercase());
    }
}

/// The files of this take: their format and texts, and which input goes to which of their tracks.
pub(in crate::takes) fn files_like(
    params: &RecordStartParams,
    sample_rate: u32,
) -> Result<(WriterConfig, ChannelMap), String> {
    let track_count = params.armed_tracks.len();
    let sample_fmt = match params.bit_depth {
        16 => SampleFormat::Pcm16,
        32 => SampleFormat::Float32,
        _ => SampleFormat::Pcm24,
    };
    let wav_format = WavFormat::new(track_count as u16, sample_rate, sample_fmt)
        .map_err(|e| format!("Invalid WAV format: {e}"))?;
    let (bext, ixml) = build_bwf_metadata(params, sample_rate, &wav_format);
    let mut config = WriterConfig::new(wav_format, bext, ixml);
    // Forced onto the drive every second, so a power cut costs no more than that. Slow drives
    // only hold up their own thread.
    config.flush_interval_secs = 1;
    // "REC START" where REC was pressed. `set_start` puts it on the exact frame.
    config.cues = (params.pre_roll_secs > 0)
        .then(|| CueChunk::pre_roll_marker(u32::from(params.pre_roll_secs) * sample_rate));
    let sources: Vec<usize> = params.armed_tracks.iter().map(|t| t.3).collect();
    let map = ChannelMap::new(
        params.input_channels,
        &sources,
        sample_fmt == SampleFormat::Float32,
    );
    Ok((config, map))
}

impl DiskRecorder {
    /// Open the take's file on the main and the backup drive, under one name that is free on
    /// both. Returns the feed for the live sound. One working drive is enough to roll.
    pub fn start(&mut self, params: RecordStartParams) -> Result<TakeFeed, String> {
        if self.active.is_some() {
            return Err("Disk recorder is already active".into());
        }
        if params.armed_tracks.is_empty() {
            return Err("No tracks armed — arm at least one track before recording".into());
        }
        let sample_rate = params.sample_rate.max(8_000);
        let (config, map) = files_like(&params, sample_rate)?;
        let file_uid = config.ixml.file_uid.clone();
        let roll = sanitize_component(&params.roll);
        let day = tc_day_samples(parse_frame_rate(&params.fps), sample_rate);
        let open =
            |dir: &PathBuf| OpeningDrive::begin(dir.join(&roll), config.clone(), map.clone(), day);
        let started = Instant::now();
        let soon = started + START_PATIENCE;
        let main = open(&self.primary_dir);
        let backup = self.backup_dir.as_ref().map(open);
        let backup = backup.map(|d| d.and_then(|d| Ok((d.names(soon)?, d))));
        // With no other drive to fall back on, give the main one time to wake up.
        let until = match backup {
            Some(Ok(_)) => soon,
            _ => started + ONLY_DRIVE_PATIENCE,
        };
        let main = main.and_then(|d| Ok((d.names(until)?, d)));

        let until = until.max(Instant::now() + BACKUP_PATIENCE);
        let (filename, main, backup) = open_both(&params, main, backup, until, soon);

        let main_path = self.primary_dir.join(&roll).join(&filename);
        if let (Err(e), None | Some(Err(_))) = (&main, &backup) {
            let and_backup = backup
                .as_ref()
                .and_then(|b| b.as_ref().err())
                .map(|b| format!(" Backup drive: {b}."))
                .unwrap_or_default();
            return Err(format!(
                "Cannot record to '{}': {e}.{and_backup} Pick another folder in Settings, Storage",
                main_path.display()
            ));
        }
        let status_of = |d: &Result<DriveWriter, String>| match d {
            Ok(d) => Arc::clone(&d.status),
            Err(e) => {
                let s = DriveStatus::default();
                s.fail(e.clone());
                Arc::new(s)
            }
        };
        let status = RecorderStatus {
            main: status_of(&main),
            backup: backup.as_ref().map(status_of),
        };
        let (main, backup) = (main.ok(), backup.and_then(Result::ok));
        let feed = TakeFeed::new(main.iter().chain(&backup), sample_rate);
        self.active = Some(ActiveRecording {
            main_path,
            main,
            backup,
            feed: None,
            filename,
            sample_rate,
            track_count: params.armed_tracks.len(),
            file_uid,
            status: Arc::new(status),
            time_reference: 0,
            started,
        });
        Ok(feed)
    }
}
