//! Per-Roll Media Hash List (`.mhl` XML compatible with Silverstack / ShotPut Pro) and
//! plain `.sha256` manifest generator & verifier (`docs/RELIABILITY_AND_DPC.md` §4.5, Q25/Q32).

use std::fs;
use std::path::{Path, PathBuf};

use quick_xml::events::{BytesDecl, BytesEnd, BytesStart, BytesText, Event};
use quick_xml::Writer;
use serde::{Deserialize, Serialize};

use crate::checksum::{hash_file_readback, FileChecksums};
use crate::error::{Result, StorageError};

/// One hashed media file entry inside a Roll manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MhlEntry {
    /// Relative path inside the Roll/drive root using forward slashes.
    pub relative_path: String,
    pub size_bytes: u64,
    pub xxh64_hex: String,
    pub sha256_hex: String,
}

impl MhlEntry {
    pub fn from_checksums(relative_path: impl Into<String>, cs: &FileChecksums) -> Self {
        Self {
            relative_path: relative_path.into().replace('\\', "/"),
            size_bytes: cs.file_size_bytes,
            xxh64_hex: cs.xxh64_hex.clone(),
            sha256_hex: cs.sha256_hex.clone(),
        }
    }
}

/// Collection of hashed takes forming a Roll's `.mhl` and `.sha256` manifests.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RollManifest {
    pub roll_name: String,
    pub creator: String,
    pub created_utc: String,
    pub entries: Vec<MhlEntry>,
}

impl RollManifest {
    pub fn new(roll_name: impl Into<String>, created_utc: impl Into<String>) -> Self {
        Self {
            roll_name: roll_name.into(),
            creator: "Resonate Recorder".into(),
            created_utc: created_utc.into(),
            entries: Vec::new(),
        }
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

    /// Render a Silverstack / ShotPut Pro compatible `.mhl` v1.1 XML document.
    pub fn to_mhl_xml(&self) -> Result<String> {
        let mut writer = Writer::new_with_indent(Vec::new(), b' ', 2);
        writer
            .write_event(Event::Decl(BytesDecl::new("1.0", Some("UTF-8"), None)))
            .map_err(|e| StorageError::Xml(e.to_string()))?;

        let mut root = BytesStart::new("hashlist");
        root.push_attribute(("version", "1.1"));
        writer
            .write_event(Event::Start(root))
            .map_err(|e| StorageError::Xml(e.to_string()))?;

        write_tag(&mut writer, "creatorinfo", None)?;
        writer
            .write_event(Event::Start(BytesStart::new("creatorinfo")))
            .map_err(|e| StorageError::Xml(e.to_string()))?;
        write_text_tag(&mut writer, "name", &self.creator)?;
        write_text_tag(&mut writer, "creationdate", &self.created_utc)?;
        writer
            .write_event(Event::End(BytesEnd::new("creatorinfo")))
            .map_err(|e| StorageError::Xml(e.to_string()))?;

        for entry in &self.entries {
            writer
                .write_event(Event::Start(BytesStart::new("hash")))
                .map_err(|e| StorageError::Xml(e.to_string()))?;
            write_text_tag(&mut writer, "file", &entry.relative_path)?;
            write_text_tag(&mut writer, "size", &entry.size_bytes.to_string())?;
            write_text_tag(&mut writer, "xxhash64be", &entry.xxh64_hex)?;
            write_text_tag(&mut writer, "sha256", &entry.sha256_hex)?;
            writer
                .write_event(Event::End(BytesEnd::new("hash")))
                .map_err(|e| StorageError::Xml(e.to_string()))?;
        }

        writer
            .write_event(Event::End(BytesEnd::new("hashlist")))
            .map_err(|e| StorageError::Xml(e.to_string()))?;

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
        for entry in &self.entries {
            let full = root_dir.join(&entry.relative_path);
            let actual = hash_file_readback(&full)?;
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

fn write_tag(_writer: &mut Writer<Vec<u8>>, _name: &str, _val: Option<&str>) -> Result<()> {
    Ok(())
}

fn write_text_tag(writer: &mut Writer<Vec<u8>>, tag: &str, value: &str) -> Result<()> {
    writer
        .write_event(Event::Start(BytesStart::new(tag)))
        .map_err(|e| StorageError::Xml(e.to_string()))?;
    writer
        .write_event(Event::Text(BytesText::new(value)))
        .map_err(|e| StorageError::Xml(e.to_string()))?;
    writer
        .write_event(Event::End(BytesEnd::new(tag)))
        .map_err(|e| StorageError::Xml(e.to_string()))?;
    Ok(())
}

fn atomic_write_text(path: &Path, content: &str) -> Result<()> {
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, content.as_bytes())?;
    fs::rename(&tmp, path)?;
    Ok(())
}
