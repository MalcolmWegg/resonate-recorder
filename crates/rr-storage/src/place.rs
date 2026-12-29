//! Place by timecode: the files of body packs and other recorders beside a take, sample for
//! sample where they belong by the time stamp in their `bext` chunk. Nothing is resampled and no
//! source is touched. Where a pack did not record there is silence.

use std::path::{Path, PathBuf};

use rr_bwf::{
    BwfReader, BwfWriter, IxmlMetadata, SampleFormat, TrackFunction, TrackInfo, WavFormat,
    WriterConfig, MAX_CHANNELS,
};

use crate::error::{Result, StorageError};

const BLOCK: usize = 16_384;

/// One file of a pack. `at`: the frame of the take where it begins, negative if it began before.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Piece {
    pub path: PathBuf,
    pub at: i64,
}

/// A pack: the same tracks through all its files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lane {
    pub names: Vec<String>,
    pub pieces: Vec<Piece>,
}

/// From one time of day to another, the short way round: a pack that ran through midnight.
pub fn from_to(from: u64, to: u64, day: u64) -> i64 {
    let day = i64::try_from(day.max(1)).unwrap_or(i64::MAX);
    let of = |t: u64| i64::try_from(t).unwrap_or(0) % day;
    let ahead = (of(to) - of(from)).rem_euclid(day);
    if ahead > day / 2 {
        ahead - day
    } else {
        ahead
    }
}

struct Source {
    file: BwfReader<std::io::BufReader<std::fs::File>>,
    at: i64,
    frames: i64,
    channels: usize,
    /// First channel of it in the new file.
    to: usize,
    /// The frame it would read next.
    next: i64,
}

impl Source {
    fn open(piece: &Piece, channels: usize, rate: u32, to: usize) -> Result<Self> {
        let file = BwfReader::open(&piece.path)?;
        let m = file.metadata();
        if m.format.sample_rate != rate || usize::from(m.format.channels) != channels {
            let name = piece.path.display();
            return Err(StorageError::InvalidConfig(format!(
                "{name} is not what it was when it was looked at"
            )));
        }
        let frames = i64::try_from(m.frame_count).unwrap_or(i64::MAX);
        Ok(Self {
            file,
            at: piece.at,
            frames,
            channels,
            to,
            next: 0,
        })
    }

    /// Put what belongs to the `n` frames from `begin` on into `out`. Returns how many it had.
    fn add(
        &mut self,
        begin: i64,
        n: usize,
        out: &mut [f32],
        all: usize,
        buf: &mut Vec<f32>,
    ) -> Result<u64> {
        let first = (begin - self.at).max(0);
        let end = (begin + n as i64 - self.at).min(self.frames);
        if end <= first {
            return Ok(0);
        }
        if self.next != first {
            self.file.seek_frame(first as u64)?;
        }
        buf.clear();
        let mut left = (end - first) as usize;
        while left > 0 {
            match self.file.read_frames_f32(left, buf)? {
                0 => break,
                got => left -= got,
            }
        }
        let skip = (self.at + first - begin) as usize;
        let got = buf.len() / self.channels;
        self.next = first + got as i64;
        for (from, to) in buf
            .chunks_exact(self.channels)
            .zip(out.chunks_exact_mut(all).skip(skip))
        {
            to[self.to..self.to + self.channels].copy_from_slice(from);
        }
        Ok(got as u64)
    }
}

fn widest(a: SampleFormat, b: SampleFormat) -> SampleFormat {
    let rank = |f: SampleFormat| match f {
        SampleFormat::Pcm16 => 0,
        SampleFormat::Pcm24 => 1,
        SampleFormat::Float32 => 2,
    };
    if rank(b) > rank(a) {
        b
    } else {
        a
    }
}

/// Write `to`: as long as `take` and with its time, with the tracks of the take itself
/// (`with_take`) and those of the packs. Returns for how many frames each pack had sound.
pub fn place_by_timecode(
    take: &Path,
    lanes: &[Lane],
    with_take: bool,
    to: &Path,
    go_on: &mut dyn FnMut() -> bool,
) -> Result<Vec<u64>> {
    let mut main = BwfReader::open(take)?;
    let meta = main.metadata().clone();
    let rate = meta.format.sample_rate;
    let own = if with_take {
        usize::from(meta.format.channels)
    } else {
        0
    };
    let all = own + lanes.iter().map(|l| l.names.len()).sum::<usize>();
    if all == 0 || all > usize::from(MAX_CHANNELS) {
        return Err(StorageError::InvalidConfig(format!(
            "{all} tracks do not go into one file"
        )));
    }
    let mut format = meta.format.sample_format;
    let mut ixml = meta.ixml.clone().unwrap_or_default();
    // It is another file than the one of the take.
    ixml.file_uid = IxmlMetadata::default().file_uid;
    ixml.tracks.truncate(own);
    let mut sources: Vec<(usize, Source)> = Vec::new();
    let mut names = Vec::new();
    let mut first = own;
    for (n, lane) in lanes.iter().enumerate() {
        for piece in &lane.pieces {
            let source = Source::open(piece, lane.names.len(), rate, first)?;
            format = widest(format, source.file.metadata().format.sample_format);
            sources.push((n, source));
        }
        first += lane.names.len();
        names.extend(lane.names.iter().cloned());
    }
    for n in ixml.tracks.len()..all {
        let index = (n + 1) as u16;
        let name = n.checked_sub(own).and_then(|n| names.get(n).cloned());
        ixml.tracks.push(TrackInfo {
            channel_index: index,
            interleave_index: index,
            name: name.unwrap_or_else(|| format!("Track {index}")),
            function: TrackFunction::Iso,
        });
    }
    let mut bext = meta.bext.clone().unwrap_or_default();
    // Written anew, from the tracks.
    bext.description.clear();
    let mut config = WriterConfig::new(WavFormat::new(all as u16, rate, format)?, bext, ixml);
    config.cues.clone_from(&meta.cues);
    config.never_overwrite = true;

    let mut writer = BwfWriter::create(to, config)?;
    let mut had = vec![0; lanes.len()];
    let (mut buf, mut block) = (Vec::new(), Vec::new());
    let mut at = 0;
    while at < meta.frame_count {
        if !go_on() {
            return Err(StorageError::Stopped);
        }
        let n = (meta.frame_count - at).min(BLOCK as u64) as usize;
        block.clear();
        block.resize(n * all, 0.0);
        if own > 0 {
            buf.clear();
            main.read_frames_f32(n, &mut buf)?;
            for (from, to) in buf.chunks_exact(own).zip(block.chunks_exact_mut(all)) {
                to[..own].copy_from_slice(from);
            }
        }
        for (lane, source) in &mut sources {
            had[*lane] += source.add(at as i64, n, &mut block, all, &mut buf)?;
        }
        writer.write_interleaved_f32(&block)?;
        at += n as u64;
    }
    writer.finalize()?;
    Ok(had)
}
