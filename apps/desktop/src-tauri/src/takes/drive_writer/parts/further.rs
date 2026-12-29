//! Going on in a further file after a drive failed.

use super::super::discard;
#[cfg(test)]
use super::Step;
use super::{clip, volume_of, Failed, Part, Take, TRY_AFTER_STOP};
use crate::takes::recorder_meta::shift_origination;
use crate::takes::take_parts::{further_name, further_uid, uid_in};
#[cfg(test)]
use rr_bwf::BwfError;
use rr_bwf::{PolyBwfWriter, WriterConfig};
use std::time::{Duration, Instant};

/// Further files a take may have on one drive.
pub(super) const FURTHER_FILES: u32 = 4;

/// One that fails this soon counts double.
pub(super) const AT_ONCE: Duration = Duration::from_secs(5);

pub(super) const TRY_EVERY: Duration = Duration::from_secs(1);

/// Names tried for one further file.
pub(super) const NAMES_TO_TRY: u32 = 20;

impl Take<'_> {
    /// `false` = the take is over on this drive.
    pub(super) fn go_on(&mut self, mut failed: Failed) -> bool {
        loop {
            if self.status.parts().len() > 1 && self.opened.elapsed() < AT_ONCE {
                self.left = self.left.saturating_sub(1);
            }
            // The feed may have given the drive up already.
            if !failed.try_another || self.left == 0 || self.status.error().is_some() {
                self.status.fail(failed.why);
                let _ = self.close(true);
                return false;
            }
            self.status.trouble_is(&failed.why, None);
            let _ = self.close(true);
            if !self.open_further(&failed.why) {
                return false;
            }
            let again: Vec<_> = self.kept.iter().cloned().collect();
            let mut puts = again.iter().map(|(end, sound)| self.put(*end, sound));
            match puts.find_map(Result::err) {
                Some(e) => failed = e,
                None => return true,
            }
        }
    }

    /// Try until there is a further file, or no hope.
    pub(super) fn open_further(&mut self, why: &str) -> bool {
        loop {
            let e = match self.further_file() {
                Ok(name) => {
                    self.left -= 1;
                    self.opened = Instant::now();
                    self.status.trouble_is(why, Some(name));
                    return true;
                }
                Err(e) => e,
            };
            let too_late = self.status.stopped_for() > TRY_AFTER_STOP;
            if too_late || !e.try_another {
                self.status
                    .fail(format!("{why}. No further file could be opened: {}", e.why));
            }
            if self.status.error().is_some() {
                return false;
            }
            std::thread::sleep(TRY_EVERY);
        }
    }

    pub(super) fn further_file(&mut self) -> Result<String, Failed> {
        self.is_home()?;
        let n = self.status.parts().len() + 1;
        for again in 0..NAMES_TO_TRY {
            let name = further_name(&self.stem, n, again);
            let path = self.home.folder.join(&name);
            #[cfg(test)]
            if let Some(fault) = &self.home.fault {
                fault(Step::Open(&path)).map_err(BwfError::from)?;
            }
            let file = match PolyBwfWriter::create(&path, self.config(n)) {
                Ok(f) => f,
                Err(e) if e.is_name_taken() => continue,
                Err(e) => return Err(e.into()),
            };
            // The drive may have gone in this very moment.
            if let Err(e) = self.is_home() {
                discard(&mut Some(file));
                return Err(e);
            }
            self.file = Some(file);
            self.status
                .with_parts(|p| p.push(Part::new(path, self.first)));
            return Ok(name);
        }
        Err(Failed {
            why: "there is no free name".into(),
            try_another: false,
        })
    }

    /// Like the first file, but for its own time, and the marker only if REC is in it.
    pub(super) fn config(&self, n: usize) -> WriterConfig {
        let mut c = self.home.config.clone();
        c.ixml.file_uid = further_uid(&c.ixml.file_uid, n, self.first);
        c.bext.time_reference = self.time();
        shift_origination(
            &mut c.bext,
            self.first / u64::from(c.format.sample_rate.max(1)),
        );
        if let Some((_, pre_roll)) = self.start {
            let at = pre_roll.checked_sub(clip(self.first));
            let point = c.cues.as_mut().and_then(|c| c.points.first_mut());
            match (point, at) {
                (Some(point), Some(at)) => point.sample_offset = at,
                _ => c.cues = None,
            }
        }
        c
    }

    /// Is the folder still on the drive the take began on? After a drive is pulled out its folder
    /// can be an ordinary one on the system disk, or belong to the next stick.
    pub(super) fn is_home(&self) -> Result<(), Failed> {
        let folder = &self.home.folder;
        let first = self.status.parts().into_iter().next();
        // The next stick may get the number of the last one, but it does not have this take. A
        // folder that is missing altogether may be made again.
        let there = first.as_ref().is_some_and(|p| p.path.is_file()) || !folder.is_dir();
        let same = there && self.volume.is_some() && volume_of(folder) == self.volume;
        // Plugged in again, a drive may get another number. The take's own first file tells.
        let has_it = || {
            let uid = uid_in(&first?.path)?;
            Some(uid == self.home.config.ixml.file_uid)
        };
        if same || has_it() == Some(true) {
            return Ok(());
        }
        Err(Failed {
            why: "the drive is gone, or another one is in its place".into(),
            try_another: true,
        })
    }
}
