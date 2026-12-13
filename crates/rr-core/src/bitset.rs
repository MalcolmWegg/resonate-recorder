//! Fixed-capacity 512-channel bitsets (plain and lock-free atomic) for RT audio routing.
//!
//! Scales seamlessly from 2 to 512 channels with O(1) branchless checks and zero heap allocations
//! (`docs/PLAYBACK_AND_TOOLKIT.md` §4.1).

use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

/// Maximum logical track/channel capacity supported by the engine.
pub const MAX_TRACKS: usize = 512;
/// Number of 64-bit words backing [`ChannelBitset`] (`8 * 64 = 512`).
pub const BITSET_WORDS: usize = MAX_TRACKS / 64;

/// Copyable 512-bit channel mask (`[u64; 8]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ChannelBitset {
    words: [u64; BITSET_WORDS],
}

impl ChannelBitset {
    /// Empty bitset with all 512 channels cleared.
    #[inline]
    pub const fn empty() -> Self {
        Self {
            words: [0u64; BITSET_WORDS],
        }
    }

    /// Create a bitset with channels `0..count` set (clamped to `MAX_TRACKS`).
    pub fn first_n(count: usize) -> Self {
        let mut bs = Self::empty();
        let n = count.min(MAX_TRACKS);
        for i in 0..n {
            bs.set(i);
        }
        bs
    }

    /// Construct from raw 64-bit words.
    #[inline]
    pub const fn from_words(words: [u64; BITSET_WORDS]) -> Self {
        Self { words }
    }

    /// Return underlying 64-bit words.
    #[inline]
    pub const fn words(&self) -> &[u64; BITSET_WORDS] {
        &self.words
    }

    /// Set bit `idx` (`0..512`). Out-of-range indices are safely ignored.
    #[inline]
    pub fn set(&mut self, idx: usize) {
        if idx < MAX_TRACKS {
            self.words[idx >> 6] |= 1u64 << (idx & 63);
        }
    }

    /// Clear bit `idx` (`0..512`). Out-of-range indices are safely ignored.
    #[inline]
    pub fn clear(&mut self, idx: usize) {
        if idx < MAX_TRACKS {
            self.words[idx >> 6] &= !(1u64 << (idx & 63));
        }
    }

    /// Set bit `idx` to `enabled`.
    #[inline]
    pub fn set_value(&mut self, idx: usize, enabled: bool) {
        if enabled {
            self.set(idx);
        } else {
            self.clear(idx);
        }
    }

    /// Test whether bit `idx` is set (`false` if out of range).
    #[inline]
    pub const fn contains(&self, idx: usize) -> bool {
        if idx >= MAX_TRACKS {
            return false;
        }
        (self.words[idx >> 6] & (1u64 << (idx & 63))) != 0
    }

    /// Clear all 512 bits.
    #[inline]
    pub fn clear_all(&mut self) {
        self.words = [0u64; BITSET_WORDS];
    }

    /// True if any bit is set.
    #[inline]
    pub fn any(&self) -> bool {
        let mut acc = 0u64;
        for w in self.words {
            acc |= w;
        }
        acc != 0
    }

    /// Total number of set bits.
    #[inline]
    pub fn count_ones(&self) -> usize {
        self.words.iter().map(|w| w.count_ones() as usize).sum()
    }

    /// Bitwise OR of two bitsets.
    #[inline]
    pub fn union(&self, other: &Self) -> Self {
        let mut out = [0u64; BITSET_WORDS];
        for i in 0..BITSET_WORDS {
            out[i] = self.words[i] | other.words[i];
        }
        Self { words: out }
    }

    /// Bitwise AND of two bitsets.
    #[inline]
    pub fn intersection(&self, other: &Self) -> Self {
        let mut out = [0u64; BITSET_WORDS];
        for i in 0..BITSET_WORDS {
            out[i] = self.words[i] & other.words[i];
        }
        Self { words: out }
    }

    /// Iterate over set channel indices in ascending order.
    pub fn iter_ones(&self) -> BitsetIter {
        BitsetIter {
            words: self.words,
            word_idx: 0,
        }
    }
}

/// Allocation-free iterator over set indices in a [`ChannelBitset`].
pub struct BitsetIter {
    words: [u64; BITSET_WORDS],
    word_idx: usize,
}

impl Iterator for BitsetIter {
    type Item = usize;

    fn next(&mut self) -> Option<Self::Item> {
        while self.word_idx < BITSET_WORDS {
            let w = self.words[self.word_idx];
            if w != 0 {
                let tz = w.trailing_zeros() as usize;
                self.words[self.word_idx] &= w - 1;
                return Some((self.word_idx << 6) + tz);
            }
            self.word_idx += 1;
        }
        None
    }
}

/// Lock-free 512-channel atomic bitset safe for UI writes and RT audio reads.
#[derive(Debug)]
pub struct AtomicChannelBitset {
    words: [AtomicU64; BITSET_WORDS],
}

impl Default for AtomicChannelBitset {
    fn default() -> Self {
        Self::empty()
    }
}

impl AtomicChannelBitset {
    /// Create an empty atomic bitset.
    pub fn empty() -> Self {
        Self {
            words: std::array::from_fn(|_| AtomicU64::new(0)),
        }
    }

    /// Load a snapshot of all 512 bits without locks or allocations.
    #[inline]
    pub fn snapshot(&self) -> ChannelBitset {
        let mut words = [0u64; BITSET_WORDS];
        for (dst, src) in words.iter_mut().zip(self.words.iter()) {
            *dst = src.load(Ordering::Relaxed);
        }
        ChannelBitset { words }
    }

    /// Overwrite all 512 bits from `bitset`.
    #[inline]
    pub fn store(&self, bitset: &ChannelBitset) {
        for (dst, src) in self.words.iter().zip(bitset.words.iter()) {
            dst.store(*src, Ordering::Relaxed);
        }
    }

    /// Atomically set bit `idx`.
    #[inline]
    pub fn set(&self, idx: usize) {
        if idx < MAX_TRACKS {
            self.words[idx >> 6].fetch_or(1u64 << (idx & 63), Ordering::Relaxed);
        }
    }

    /// Atomically clear bit `idx`.
    #[inline]
    pub fn clear(&self, idx: usize) {
        if idx < MAX_TRACKS {
            self.words[idx >> 6].fetch_and(!(1u64 << (idx & 63)), Ordering::Relaxed);
        }
    }

    /// Atomically test bit `idx`.
    #[inline]
    pub fn contains(&self, idx: usize) -> bool {
        if idx >= MAX_TRACKS {
            return false;
        }
        (self.words[idx >> 6].load(Ordering::Relaxed) & (1u64 << (idx & 63))) != 0
    }

    /// Clear all 512 bits.
    #[inline]
    pub fn clear_all(&self) {
        for w in &self.words {
            w.store(0, Ordering::Relaxed);
        }
    }

    /// Set `idx` exclusively (clears every other bit).
    #[inline]
    pub fn set_exclusive(&self, idx: usize) {
        for (w_idx, w) in self.words.iter().enumerate() {
            let val = if idx < MAX_TRACKS && (idx >> 6) == w_idx {
                1u64 << (idx & 63)
            } else {
                0
            };
            w.store(val, Ordering::Relaxed);
        }
    }

    /// True if any bit is set.
    #[inline]
    pub fn any(&self) -> bool {
        self.snapshot().any()
    }
}
