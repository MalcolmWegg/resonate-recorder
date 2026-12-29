//! One take, from the drive that has it to the one that lacks it.

use std::path::{Path, PathBuf};

use rr_bwf::read_metadata;
use rr_storage::{copy_checked, Copied, FileChecksums, StorageError};

use super::lists::Known;
use crate::cart::types::TakeDto;
use crate::takes::take_ops_bridge::write_take_files;

#[derive(Debug, PartialEq, Eq)]
pub enum Failed {
    /// A take began.
    Stopped,
    Because(String),
}

impl From<StorageError> for Failed {
    fn from(e: StorageError) -> Self {
        match e {
            StorageError::Stopped => Self::Stopped,
            StorageError::ChecksumMismatch { path, .. } => Self::Because(format!(
                "{} is not what was recorded, so it was not copied",
                path.display()
            )),
            e => Self::Because(e.to_string()),
        }
    }
}

pub struct Job {
    take: TakeDto,
    from: PathBuf,
    to_root: PathBuf,
    to: PathBuf,
}

/// What has to be copied for `take`, if both drives are there.
pub fn job_for(take: &TakeDto, there: &[PathBuf]) -> Option<Job> {
    let from = PathBuf::from(take.file_path.as_deref()?);
    let home = there.iter().find(|root| from.starts_with(root))?;
    let to_root = there.iter().find(|root| *root != home)?.clone();
    let to = to_root.join(from.strip_prefix(home).ok()?);
    from.is_file().then(|| Job {
        take: take.clone(),
        from,
        to_root,
        to,
    })
}

fn uid(path: &Path) -> Option<String> {
    Some(read_metadata(path).ok()?.ixml?.file_uid)
}

impl Job {
    /// `asked`: by the operator. If not, a whole copy that differs is left alone: nobody can
    /// say which of the two is the good one, and the alarm about it stays.
    pub fn run(
        &self,
        asked: bool,
        known: &mut Known,
        go_on: &mut dyn FnMut() -> bool,
    ) -> Result<FileChecksums, Failed> {
        if self.to.is_file() {
            // A swapped drive may hold another recording under the same name.
            if uid(&self.to).is_some_and(|there| uid(&self.from) != Some(there)) {
                let to = self.to.display();
                let why = format!("another recording has its name on that drive ({to})");
                return Err(Failed::Because(why));
            }
            // An edit made while the drive was away. A torn copy cannot take it, and is replaced.
            let both = TakeDto {
                backup_path: Some(self.to.display().to_string()),
                ..self.take.clone()
            };
            let _ = write_take_files(&both);
            let len = |p: &Path| p.metadata().map(|m| m.len()).ok();
            if !asked && len(&self.to) == len(&self.from) {
                let there = known.read(&self.to, go_on)?;
                let same = match &self.take.sha256 {
                    Some(want) => *want == there.sha256_hex,
                    None => known.read(&self.from, go_on)? == there,
                };
                return if same {
                    Ok(there)
                } else {
                    let why = "the two copies differ and both were left alone";
                    Err(Failed::Because(why.to_owned()))
                };
            }
        }
        let want = self.take.sha256.as_deref();
        let copied = copy_checked(&self.from, &self.to, &self.to_root, want, go_on)?;
        if let Copied::New(sums) = &copied {
            known.remember(&self.to, sums);
        }
        Ok(copied.checksums().clone())
    }

    /// The take list after the copy: the main drive's file comes first again.
    pub fn note(&self, take: &mut TakeDto, main_dir: &Path, copy: &FileChecksums) {
        let to = Some(self.to.display().to_string());
        if self.to_root == main_dir {
            take.backup_path = std::mem::replace(&mut take.file_path, to);
        } else {
            take.backup_path = to;
        }
        take.sha256 = Some(copy.sha256_hex.clone());
        take.mirror_verified = Some(true);
    }
}
