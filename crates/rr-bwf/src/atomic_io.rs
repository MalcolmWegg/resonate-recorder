//! Shared atomic sibling-file rewrite helper for re-tagging and crash recovery fallbacks.

use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;

use crate::error::{BwfError, Result};

/// Rewrite `target` atomically via a sibling temp file (`header` + exact byte slice of `target`
/// starting at `src_offset` for `copy_bytes`, plus optional 1-byte zero RIFF alignment pad).
pub fn atomic_rewrite_payload(
    target: &Path,
    header: &[u8],
    src_offset: u64,
    copy_bytes: u64,
    append_pad_byte: bool,
    tmp_suffix: &str,
) -> Result<()> {
    let parent = target.parent().unwrap_or_else(|| Path::new("."));
    let base_name = target
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "bwf".to_owned());
    let tmp_path = parent.join(format!(".{base_name}.{tmp_suffix}"));

    let copy_res = (|| -> Result<()> {
        let mut src = File::open(target)?;
        let mut dst = File::create(&tmp_path)?;
        dst.write_all(header)?;
        src.seek(SeekFrom::Start(src_offset))?;
        copy_exact_streaming(&mut src, &mut dst, copy_bytes)?;
        if append_pad_byte {
            dst.write_all(&[0u8])?;
        }
        dst.sync_all()?;
        Ok(())
    })();

    if let Err(err) = copy_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    fs::rename(&tmp_path, target).map_err(|e| {
        let _ = fs::remove_file(&tmp_path);
        BwfError::Io(e)
    })?;
    Ok(())
}

fn copy_exact_streaming(src: &mut File, dst: &mut File, mut remaining: u64) -> Result<()> {
    let mut buf = [0u8; 65_536];
    while remaining > 0 {
        let to_read = (remaining as usize).min(buf.len());
        let n = src.read(&mut buf[..to_read])?;
        if n == 0 {
            return Err(BwfError::CorruptFile(
                "unexpected EOF while copying audio payload".into(),
            ));
        }
        dst.write_all(&buf[..n])?;
        remaining -= n as u64;
    }
    Ok(())
}
