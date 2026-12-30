//! A take from REC to STOP.

use super::{
    DesktopEngine, BANNER_AUDIO_RESTART, BANNER_BACKUP_FAIL, BANNER_DROPOUT, BANNER_LTC_LOST,
    BANNER_NO_INPUT, BANNER_PREROLL_SHORT, BANNER_REC_FAIL, BANNER_TC_DRIFT, BANNER_UNPATCHED,
};
use crate::cart::types::{FullStateDto, TakeDto, UiTransportState};
use crate::takes::drive_writer::TakeFeed;
use crate::takes::persistence_bridge::persist_takes;
use crate::takes::recorder_bridge::build_start_params;
use crate::takes::take_journal::{join_notes, TakeJournal, BANNER_FOLDER, BANNER_TAKE_RECOVERED};
use crate::takes::take_parts::entries;
use crate::timecode::tc_clock::{format_duration_hms, parse_frame_rate, samples_to_tc_str};
use crate::timecode::tc_engine::LTC_LOST_NOTE;
use std::time::Duration;

/// How a take begins.
#[derive(Default)]
struct Head {
    /// Timecode of its first sample, in samples.
    time_reference: u64,
    /// Samples before REC was pressed.
    pre_roll: u64,
    /// Samples lost in the sound before now that is in the take, and the length of that sound.
    lost: u64,
    length: Duration,
}

impl DesktopEngine {
    pub fn start_record(&mut self) -> Result<&FullStateDto, String> {
        self.start_record_from(None)
    }

    /// `from`: the capture frame the take is about, already past. The pre-roll lies before it.
    pub(crate) fn start_record_from(&mut self, from: Option<u64>) -> Result<&FullStateDto, String> {
        if self.is_recording() {
            return Ok(&self.state);
        }
        if self.installing_update {
            return Err("An update is being installed".into());
        }
        // The take is about what is heard from now on, however long the drive takes to be ready.
        let pressed = from.unwrap_or_else(|| self.audio.live_dsp.abs_frames());
        self.may_roll()?;
        if from.is_none() {
            self.auto_roll.begun_by_hand();
        }
        self.test_minute.stop();
        self.be_quiet();

        let live = self
            .audio
            .live_active
            .then_some((self.audio.active_channels, self.audio.active_sample_rate));
        self.update_tc();
        let params = build_start_params(&self.state, live, self.clock.utc_offset_secs());
        let sample_rate = params.sample_rate;
        let unpatched: Vec<String> = if live.is_some() {
            params
                .armed_tracks
                .iter()
                .filter(|t| t.3 >= self.audio.active_channels)
                .map(|t| t.1.clone())
                .collect()
        } else {
            Vec::new()
        };
        let feed = self.recorder.start(params)?;
        let rate = parse_frame_rate(&self.state.fps);

        let head = match live {
            Some(_) => self.attach(feed, pressed, sample_rate)?,
            None => {
                self.recorder.keep_feed(feed);
                let now_abs = self.audio.live_dsp.abs_frames();
                Head {
                    time_reference: self.tc.take_started(now_abs),
                    ..Head::default()
                }
            }
        };
        self.recorder.set_start(head.time_reference, head.pre_roll);

        self.rolling.live = live.is_some();
        self.rolling.sample_rate = sample_rate;
        self.count_from_here(&head);
        self.clear_banner(BANNER_AUDIO_RESTART);
        self.rolling.start_tc = samples_to_tc_str(head.time_reference, rate, sample_rate);
        self.clear_banner(BANNER_TAKE_RECOVERED);
        self.clear_banner("SETTINGS");
        self.clear_banner(crate::system::power_watch::BANNER_POWER_CLOSED);
        self.forget_roll_news();
        self.open_journal();
        self.state.transport = UiTransportState::Recording;
        self.bump_state_rev();
        self.clear_banner("CLOSE_GUARD");
        self.clear_banner(BANNER_DROPOUT);
        self.clear_banner(BANNER_REC_FAIL);
        self.clear_banner(BANNER_BACKUP_FAIL);
        let now = std::time::Instant::now();
        self.console_log.begin(&self.state.tracks, now);
        self.warn_about_failed_drives();
        self.warn_about_unpatched(&unpatched);
        Ok(&self.state)
    }

    /// Why no take can begin now.
    fn may_roll(&mut self) -> Result<(), String> {
        if self.audio.opening {
            return Err("Audio interface is still opening — try again in a moment".into());
        }
        if !self.audio.live_active && !self.allow_offline_record {
            let msg =
                "NO AUDIO INPUT — select an interface in Settings → Audio Engine before rolling";
            self.push_banner("CRITICAL", BANNER_NO_INPUT, msg);
            return Err(msg.into());
        }
        if self.audio.live_active && self.audio.frames_captured() == 0 {
            return Err(
                "Audio interface has not delivered any audio yet — wait a moment and roll again"
                    .into(),
            );
        }
        self.clear_banner(BANNER_NO_INPUT);
        if let Some(err) = self
            .audio
            .telemetry()
            .stream_error
            .filter(|_| self.audio.live_active)
        {
            return Err(format!(
                "Audio input failed ({err}) — reselect the interface in Settings before recording"
            ));
        }
        Ok(())
    }

    /// Nothing the operator does not want in the take sounds any more.
    fn be_quiet(&mut self) {
        self.playback.stop_playback();
        self.meters.clear_clips(None);
        if self.state.tone_active && !self.state.hold_tone_on_rec {
            self.state.tone_active = false;
            self.tone.set_active(false);
            self.playback.stop_tone();
        }
    }

    /// The input goes to the take, beginning with the pre-roll before `pressed`.
    fn attach(&mut self, feed: TakeFeed, pressed: u64, rate: u32) -> Result<Head, String> {
        let per_sec = f64::from(rate.max(1));
        let pre = u64::from(self.state.pre_roll_secs);
        let ago = (self.audio.live_dsp.abs_frames()).saturating_sub(pressed);
        let want = pre * u64::from(rate) + ago;
        self.audio
            .live_dsp
            .set_frame_rate(parse_frame_rate(&self.state.fps));
        let Some(info) = self.audio.attach_record(feed, want) else {
            let _ = self.recorder.stop();
            return Err("Audio capture is not responding — reselect the interface".into());
        };
        if pre > 0 && info.preroll_frames + u64::from(rate) / 10 < want {
            let got = info.preroll_frames.saturating_sub(ago) as f64 / per_sec;
            let msg = format!(
                "PRE-ROLL SHORT: only {got:.1} s of {pre} s buffered (interface was just opened)"
            );
            self.push_banner("WARNING", BANNER_PREROLL_SHORT, &msg);
        } else {
            self.clear_banner(BANNER_PREROLL_SHORT);
        }
        self.update_tc();
        Ok(Head {
            time_reference: self.tc.take_started(info.start_abs_frame),
            pre_roll: pressed.saturating_sub(info.start_abs_frame),
            lost: info.lost_frames * self.audio.active_channels as u64,
            length: Duration::from_secs_f64(info.preroll_frames as f64 / per_sec),
        })
    }

    /// What is lost or restarted from now on belongs to this take.
    fn count_from_here(&mut self, head: &Head) {
        self.rolling.drop_base = self
            .audio
            .health
            .dropped_samples
            .load(std::sync::atomic::Ordering::Relaxed)
            .saturating_sub(head.lost);
        self.rolling.left_out_base = self
            .audio
            .health
            .left_out
            .load(std::sync::atomic::Ordering::Relaxed);
        let before = self.audio.health.restarts();
        let is_in_it = before.last.is_some_and(|t| t.elapsed() < head.length);
        self.rolling.restarts_base = before.count - u64::from(is_in_it);
    }

    fn warn_about_unpatched(&mut self, unpatched: &[String]) {
        if unpatched.is_empty() {
            self.clear_banner(BANNER_UNPATCHED);
        } else {
            self.push_banner(
                "WARNING",
                BANNER_UNPATCHED,
                &format!(
                    "Recording silence on unpatched track(s): {}",
                    unpatched.join(", ")
                ),
            );
        }
    }

    /// The rolling (or just finished) take as the take list shows it, before its length is known.
    pub(super) fn take_entry(
        &self,
        file_path: String,
        backup_path: Option<String>,
        filename: String,
        track_count: usize,
    ) -> TakeDto {
        TakeDto {
            id: String::new(),
            scene: self.state.scene.clone(),
            take: self.state.take,
            roll: self.state.roll.clone(),
            tc_start: self.rolling.start_tc.clone(),
            duration_secs: 0.0,
            duration_tc: format_duration_hms(0.0),
            track_count,
            circled: false,
            wild_track: self.state.wild_armed,
            false_take: false,
            notes: self.state.notes.clone(),
            filename,
            file_path: Some(file_path),
            verified: false,
            track_names: self
                .state
                .tracks
                .iter()
                .filter(|t| t.armed && !t.ltc_channel)
                .map(|t| t.name.clone())
                .collect(),
            sample_rate: Some(self.rolling.sample_rate),
            sha256: None,
            // Decided by the read-back SHA-256 comparison in `take_verify` (never assumed).
            mirror_verified: None,
            backup_path,
            edit_owed: false,
            moving: None,
            new_name: None,
        }
    }

    /// Leave a description of the rolling take on the drive in case it is cut off.
    pub(super) fn open_journal(&mut self) {
        let Some((file, backup, name, tracks)) = self.recorder.active_files() else {
            return;
        };
        if !self.recorder.main_is_open() {
            return; // It goes on the main drive, which is not working. The operator knows.
        }
        let take = self.take_entry(file, backup, name, tracks);
        let dir = std::path::PathBuf::from(self.recorder_primary_dir());
        let uid = self.recorder.active_uid().unwrap_or_default();
        match TakeJournal::begin(&dir, &take, uid) {
            Ok(j) => self.rolling.journal = Some(j),
            Err(e) => self.push_banner(
                "WARNING",
                BANNER_FOLDER,
                &format!("This take is recording, but could not be repaired automatically if the app stopped: {e}"),
            ),
        }
    }

    pub fn stop_record(&mut self) -> Result<&FullStateDto, String> {
        if !self.is_recording() {
            self.do_not_roll_again();
            return Ok(&self.state);
        }
        if self.rolling.live {
            self.audio.detach_record();
        }
        let summary = self.recorder.stop();
        let recorded = match &summary {
            Ok(Some(s)) => s.frames_written,
            _ => 0,
        };
        self.update_tc();
        self.tc.take_ended(recorded);
        self.tc_saved.at = None;
        self.clear_banner(BANNER_LTC_LOST);
        self.clear_banner(BANNER_TC_DRIFT);
        self.clear_banner(BANNER_UNPATCHED);
        self.state.transport = UiTransportState::Idle;
        self.bump_state_rev();
        self.clear_banner("CLOSE_GUARD");
        let summary = match summary {
            Ok(Some(s)) => s,
            Ok(None) => {
                let msg = "Recorder was not running — no file was written for this take";
                self.push_banner("CRITICAL", BANNER_REC_FAIL, msg);
                return Err(msg.into());
            }
            Err(e) => {
                self.push_banner("CRITICAL", BANNER_REC_FAIL, &e);
                // Whatever reached the drive is still a take.
                drop(self.rolling.journal.take());
                self.recovered_takes = self.recover_interrupted_takes();
                return Err(e);
            }
        };

        let dropped = self
            .audio
            .health
            .dropped_samples
            .load(std::sync::atomic::Ordering::Relaxed)
            .saturating_sub(self.rolling.drop_base);
        let wild = self.state.wild_armed;
        let notes = self.notes_of_take(summary.note.as_deref(), dropped);
        if let Some(ref e) = summary.primary_error {
            self.push_banner("CRITICAL", BANNER_REC_FAIL, e);
        }
        if let Some(ref e) = summary.backup_error {
            self.warn_about_backup(e);
        }

        let (parts, start) = (summary.parts, summary.time_reference);
        let entry = TakeDto {
            duration_secs: summary.duration_secs,
            duration_tc: format_duration_hms(summary.duration_secs),
            notes,
            verified: summary.verified,
            sample_rate: Some(summary.sample_rate),
            mirror_verified: summary.backup_failed.then_some(false),
            ..self.take_entry(
                summary.file_path,
                summary.backup_path,
                summary.filename,
                summary.track_count,
            )
        };
        let pdir = std::path::PathBuf::from(self.recorder.storage_paths().primary_dir);
        // Usually one. After a drive error, one for each file the take is in.
        let mut takes = match parts.is_empty() {
            true => vec![entry],
            false => entries(&entry, &parts, start, &self.state.fps),
        };
        for t in &mut takes {
            t.id = self.next_take_id();
            self.state.takes.insert(0, t.clone());
        }
        self.state.notes.clear();
        if !wild {
            self.state.take = self.state.take.saturating_add(1);
        }
        self.state.wild_armed = false;
        persist_takes(&takes, &self.state, &pdir);
        if let Some(j) = self.rolling.journal.take() {
            j.finish();
        }
        self.refresh_drives();
        Ok(&self.state)
    }

    /// What the operator wrote, and what happened in the take.
    fn notes_of_take(&mut self, of_the_drives: Option<&str>, dropped: u64) -> String {
        let mut notes = self.state.notes.clone();
        if let Some(n) = of_the_drives {
            notes = join_notes(&notes, n);
        }
        if dropped > 0 {
            let msg = format!("AUDIO DROPOUT in this take: {}", self.loss(dropped));
            self.push_banner("CRITICAL", BANNER_DROPOUT, &msg);
            notes = join_notes(&notes, &msg);
        }
        if let Some(msg) = self.restarted() {
            notes = join_notes(&notes, &msg);
        }
        if let Some(msg) = self.console_log.end(std::time::Instant::now()) {
            notes = join_notes(&notes, &msg);
        }
        if self.tc.lost_in_take {
            let note = format!("{LTC_LOST_NOTE} ({} lost during take)", self.tc_name());
            notes = join_notes(&notes, &note);
        }
        if self.tc.jumped_in_take(0) {
            let note = format!(
                "TC JUMP: {} moved during take, file TC counts on",
                self.tc_name()
            );
            notes = join_notes(&notes, &note);
        } else if let Some(d) = self.tc.drift_in_take() {
            let note = format!(
                "TC DRIFT: at the end the timecode was {:.2} frames {} of this file ({:.0} ppm)",
                d.frames.abs(),
                if d.frames > 0.0 { "ahead" } else { "behind" },
                d.ppm.abs()
            );
            notes = join_notes(&notes, &note);
        }
        notes
    }

    pub fn mark_false_take(&mut self) -> Result<&FullStateDto, String> {
        if self.is_recording() {
            self.stop_record()?;
        }
        let current_take = self.state.take;
        let newest = self.state.takes.first().map(|t| t.id.clone());
        let all = newest.map_or(Vec::new(), |id| self.all_parts(&id));
        if let Some(latest) = self.state.takes.first_mut() {
            if !latest.false_take {
                latest.false_take = true;
                latest.circled = false;
                // Only reuse the take number if it is the one we just advanced past.
                if !latest.wild_track && latest.take + 1 == current_take && current_take > 1 {
                    self.state.take = latest.take;
                }
            }
        }
        // The newest one's files are written right away, those of its other parts after them.
        for t in self.state.takes.iter_mut().skip(1) {
            if all.contains(&t.id) && !t.false_take {
                (t.false_take, t.circled, t.edit_owed) = (true, false, true);
            }
        }
        let of_it = |t: &&TakeDto| all.contains(&t.id);
        let takes: Vec<TakeDto> = self.state.takes.iter().filter(of_it).cloned().collect();
        let pdir = std::path::PathBuf::from(self.recorder.storage_paths().primary_dir);
        persist_takes(&takes, &self.state, &pdir);
        Ok(&self.state)
    }
}
