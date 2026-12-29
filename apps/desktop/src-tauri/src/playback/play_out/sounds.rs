//! Sounds kept ready in memory.

use crate::playback::play_mix::Pcm;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

/// Of all sounds that are kept ready, as 16 bit: about 45 minutes.
pub(super) const MAX_BYTES: usize = 500_000_000;

/// Sounds the page has handed over, ready to be played.
#[derive(Default)]
pub struct Sounds(Mutex<BTreeMap<String, Kept>>);

pub(super) enum Kept {
    Coming(Pcm),
    Ready(Arc<Pcm>),
}

impl Kept {
    fn bytes(&self) -> usize {
        let pcm = match self {
            Self::Coming(p) => p,
            Self::Ready(p) => p,
        };
        pcm.data.len() * 2
    }
}

impl Sounds {
    pub(super) fn lock(&self) -> Result<std::sync::MutexGuard<'_, BTreeMap<String, Kept>>, String> {
        self.0.lock().map_err(|_| "the sounds are gone".to_owned())
    }

    /// One more piece, 16 bit little endian. `at` = samples before it.
    pub(super) fn add(
        &self,
        name: &str,
        format: (usize, u32),
        at: usize,
        last: bool,
        piece: &[u8],
    ) -> Result<(), String> {
        let (channels, rate) = format;
        if !(1..=2).contains(&channels) || !(8_000..=384_000).contains(&rate) {
            return Err("not a sound this can play".into());
        }
        let mut all = self.lock()?;
        let others: usize = all
            .iter()
            .filter(|(n, _)| *n != name)
            .map(|(_, k)| k.bytes())
            .sum();
        let mut pcm = match all.remove(name) {
            Some(Kept::Coming(pcm)) if at > 0 => pcm,
            _ => Pcm {
                data: Vec::new(),
                channels,
                rate,
            },
        };
        if pcm.data.len() != at {
            return Err("a piece of the sound is missing".into());
        }
        if others + at * 2 + piece.len() > MAX_BYTES {
            return Err("too many sounds are loaded".into());
        }
        let samples = piece
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| i16::from_le_bytes(*b));
        pcm.data.extend(samples);
        let kept = match last {
            true => Kept::Ready(Arc::new(pcm)),
            false => Kept::Coming(pcm),
        };
        all.insert(name.to_owned(), kept);
        Ok(())
    }

    pub(super) fn get(&self, name: &str) -> Result<Arc<Pcm>, String> {
        match self.lock()?.get(name) {
            Some(Kept::Ready(pcm)) => Ok(Arc::clone(pcm)),
            _ => Err("this sound is not loaded yet".into()),
        }
    }
}
