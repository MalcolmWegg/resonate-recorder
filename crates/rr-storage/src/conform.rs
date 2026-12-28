//! One polyphonic file into one file per track (Q4).

use std::path::{Path, PathBuf};

use rr_bwf::{BwfReader, MonoBwfWriter, WriterConfig};

use crate::error::Result;

/// Split a Polyphonic BWF file into Monophonic ISO WAVs (`_T01.._T64`) under `output_root` (Q4).
pub fn split_poly_to_mono(poly_path: &Path, output_root: &Path) -> Result<Vec<PathBuf>> {
    let mut reader = BwfReader::open(poly_path)?;
    let meta = reader.metadata().clone();
    let cfg = WriterConfig::new(
        meta.format,
        meta.bext.clone().unwrap_or_default(),
        meta.ixml.clone().unwrap_or_default(),
    );
    let mut mono = MonoBwfWriter::create(output_root, cfg)?;

    let mut scratch = Vec::new();
    loop {
        scratch.clear();
        let n = reader.read_frames_f32(4096, &mut scratch)?;
        if n == 0 {
            break;
        }
        mono.write_interleaved_f32(&scratch)?;
    }
    Ok(mono.finalize()?)
}
