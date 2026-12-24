//! Per-Roll Media Hash List (`.mhl` XML compatible with Silverstack / ShotPut Pro) and
//! plain `.sha256` manifest generator & verifier (`docs/RELIABILITY_AND_DPC.md` §4.5, Q25/Q32).

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use quick_xml::events::{BytesDecl, BytesEnd, BytesStart, BytesText, Event};
use quick_xml::Writer;
use serde::{Deserialize, Serialize};

use crate::checksum::{hash_file_while, FileChecksums};
use crate::error::{Result, StorageError};

/// One hashed media file entry inside a Roll manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MhlEntry {
    /// Relative path inside the Roll/drive root using forward slashes.
    pub relative_path: String,
    pub size_bytes: u64,
    pub xxh64_hex: String,
    pub sha256_hex: String,
    pub modified_utc: String,
    pub hashed_utc: String,
}

impl MhlEntry {
    pub fn from_checksums(relative_path: impl Into<String>, cs: &FileChecksums) -> Self {
        let now = utc_string(SystemTime::now());
        Self {
            relative_path: relative_path.into().replace('\\', "/"),
            size_bytes: cs.file_size_bytes,
            xxh64_hex: cs.xxh64_hex.clone(),
            sha256_hex: cs.sha256_hex.clone(),
            modified_utc: now.clone(),
            hashed_utc: now,
        }
    }

    /// The same, with the date of the file itself.
    pub fn of_file(relative_path: impl Into<String>, file: &Path, cs: &FileChecksums) -> Self {
        let mut entry = Self::from_checksums(relative_path, cs);
        if let Ok(changed) = fs::metadata(file).and_then(|m| m.modified()) {
            entry.modified_utc = utc_string(changed);
        }
        entry
    }
}

/// `2026-12-24T19:05:09Z`
pub fn utc_string(at: SystemTime) -> String {
    let secs = at.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let (days, s) = ((secs / 86_400) as i64, secs % 86_400);
    // Days since 1970 to a date, counted in years that begin in March.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let m = (5 * doy + 2) / 153;
    let (day, month) = (doy - (153 * m + 2) / 5 + 1, (m + 2) % 12 + 1);
    let year = yoe + era * 400 + i64::from(month <= 2);
    let (h, min, sec) = (s / 3600, s / 60 % 60, s % 60);
    format!("{year:04}-{month:02}-{day:02}T{h:02}:{min:02}:{sec:02}Z")
}

/// Collection of hashed takes forming a Roll's `.mhl` and `.sha256` manifests.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RollManifest {
    pub roll_name: String,
    /// The program that made it, as MHL wants to know it.
    pub creator: String,
    /// When the hashing began.
    pub created_utc: String,
    pub entries: Vec<MhlEntry>,
}

impl RollManifest {
    pub fn new(roll_name: impl Into<String>, created_utc: impl Into<String>) -> Self {
        Self {
            roll_name: roll_name.into(),
            creator: concat!("Resonate Recorder ", env!("CARGO_PKG_VERSION")).into(),
            created_utc: created_utc.into(),
            entries: Vec::new(),
        }
    }

    /// A manifest that is begun now.
    pub fn begin(roll_name: impl Into<String>) -> Self {
        Self::new(roll_name, utc_string(SystemTime::now()))
    }

    /// Add or replace an entry by `relative_path`.
    pub fn upsert(&mut self, entry: MhlEntry) {
        if let Some(existing) = self
            .entries
            .iter_mut()
            .find(|e| e.relative_path == entry.relative_path)
        {
            *existing = entry;
        } else {
            self.entries.push(entry);
        }
    }

    /// Render an `.mhl` document after the MHL 1.1 schema (mediahashlist.org). It knows no
    /// SHA-256: that is in the `.sha256` file. The names of the computer and of its user are asked
    /// for by the schema and stay empty: they are nobody's business.
    pub fn to_mhl_xml(&self) -> Result<String> {
        let mut writer = Writer::new_with_indent(Vec::new(), b' ', 2);
        let done = utc_string(SystemTime::now());
        write(
            &mut writer,
            Event::Decl(BytesDecl::new("1.0", Some("UTF-8"), None)),
        )?;
        let mut root = BytesStart::new("hashlist");
        root.push_attribute(("version", "1.1"));
        write(&mut writer, Event::Start(root))?;
        write_group(
            &mut writer,
            "creatorinfo",
            &[
                ("name", "Resonate Recorder"),
                ("username", ""),
                ("hostname", ""),
                ("tool", &self.creator),
                ("startdate", &self.created_utc),
                ("finishdate", &done),
            ],
        )?;
        for entry in &self.entries {
            write_group(
                &mut writer,
                "hash",
                &[
                    ("file", &entry.relative_path),
                    ("size", &entry.size_bytes.to_string()),
                    ("lastmodificationdate", &entry.modified_utc),
                    ("xxhash64be", &entry.xxh64_hex),
                    ("hashdate", &entry.hashed_utc),
                ],
            )?;
        }
        write(&mut writer, Event::End(BytesEnd::new("hashlist")))?;
        String::from_utf8(writer.into_inner()).map_err(|e| StorageError::Xml(e.to_string()))
    }

    /// Render standard GNU/DIT `.sha256` manifest (`<sha256>  <relative_path>\n`).
    pub fn to_sha256_text(&self) -> String {
        let mut out = String::new();
        for entry in &self.entries {
            out.push_str(&format!("{}  {}\n", entry.sha256_hex, entry.relative_path));
        }
        out
    }

    /// Atomically write `{roll_name}.mhl` and `{roll_name}.sha256` inside `root_dir`.
    pub fn write_to_dir(&self, root_dir: &Path) -> Result<(PathBuf, PathBuf)> {
        fs::create_dir_all(root_dir)?;
        let safe_roll = rr_bwf::sanitize_component(&self.roll_name);
        let mhl_path = root_dir.join(format!("{safe_roll}.mhl"));
        let sha_path = root_dir.join(format!("{safe_roll}.sha256"));

        let xml = self.to_mhl_xml()?;
        atomic_write_text(&mhl_path, &xml)?;
        atomic_write_text(&sha_path, &self.to_sha256_text())?;
        Ok((mhl_path, sha_path))
    }

    /// Verify every entry listed in this manifest against files under `root_dir`.
    pub fn verify_against_dir(&self, root_dir: &Path) -> Result<usize> {
        self.verify_while(root_dir, &mut || true)
    }

    /// The same, asking `go_on` before every block (see [`hash_file_while`]).
    pub fn verify_while(&self, root_dir: &Path, go_on: &mut dyn FnMut() -> bool) -> Result<usize> {
        for entry in &self.entries {
            let full = root_dir.join(&entry.relative_path);
            let actual = hash_file_while(&full, go_on)?;
            if !actual.sha256_hex.eq_ignore_ascii_case(&entry.sha256_hex) {
                return Err(StorageError::ChecksumMismatch {
                    path: full,
                    expected: entry.sha256_hex.clone(),
                    actual: actual.sha256_hex,
                });
            }
        }
        Ok(self.entries.len())
    }
}

fn write(writer: &mut Writer<Vec<u8>>, event: Event<'_>) -> Result<()> {
    writer
        .write_event(event)
        .map_err(|e| StorageError::Xml(e.to_string()))
}

fn write_group(writer: &mut Writer<Vec<u8>>, name: &str, tags: &[(&str, &str)]) -> Result<()> {
    write(writer, Event::Start(BytesStart::new(name)))?;
    for (tag, value) in tags {
        write(writer, Event::Start(BytesStart::new(*tag)))?;
        write(writer, Event::Text(BytesText::new(value)))?;
        write(writer, Event::End(BytesEnd::new(*tag)))?;
    }
    write(writer, Event::End(BytesEnd::new(name)))
}

fn atomic_write_text(path: &Path, content: &str) -> Result<()> {
    // The .mhl and the .sha256 may be written at the same time.
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let mut file = fs::File::create(&tmp)?;
    file.write_all(content.as_bytes())?;
    file.sync_all()?;
    drop(file);
    fs::rename(&tmp, path)?;
    Ok(())
}

#[cfg(test)]
mod mhl_tests {
    use super::*;

    #[test]
    fn dates_are_right_over_leap_years() {
        let at = |s: u64| utc_string(UNIX_EPOCH + std::time::Duration::from_secs(s));
        assert_eq!(at(0), "1970-01-01T00:00:00Z");
        assert_eq!(at(951_782_399), "2000-02-28T23:59:59Z");
        assert_eq!(at(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(at(1_798_140_309), "2026-12-24T19:25:09Z");
        assert_eq!(at(1_830_297_599), "2027-12-31T23:59:59Z");
        assert_eq!(at(1_830_297_600), "2028-01-01T00:00:00Z");
    }

    /// The order and the names of the schema (`MediaHashList_v1_1.xsd`).
    #[test]
    fn the_list_follows_the_schema() {
        let mut list = RollManifest::new("S001", "2026-12-24T19:05:09Z");
        let cs = FileChecksums {
            xxh64_hex: "00ff00ff00ff00ff".into(),
            sha256_hex: "ab".repeat(32),
            file_size_bytes: 12,
        };
        list.upsert(MhlEntry::from_checksums("A & B_T01.WAV", &cs));
        let xml = list.to_mhl_xml().unwrap();
        let tags: Vec<&str> = xml
            .split('<')
            .filter_map(|t| t.split(['>', ' ']).next())
            .filter(|t| !t.is_empty() && !t.starts_with(['/', '?']))
            .collect();
        assert_eq!(
            tags,
            [
                "hashlist",
                "creatorinfo",
                "name",
                "username",
                "hostname",
                "tool",
                "startdate",
                "finishdate",
                "hash",
                "file",
                "size",
                "lastmodificationdate",
                "xxhash64be",
                "hashdate"
            ]
        );
        assert!(xml.contains("A &amp; B_T01.WAV") && !xml.contains("abab"));
        assert!(list.to_sha256_text().starts_with(&"ab".repeat(32)));
    }
}
