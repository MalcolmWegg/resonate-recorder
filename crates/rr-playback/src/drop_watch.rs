//! Finds the places where a track fell silent for a moment: a radio mic that lost its link, a
//! loose plug. In a pause of the speech the noise of the room is still there. Here it is not.

/// Blocks per second.
const BLOCKS: u32 = 200;
/// This far below the quietest the track has been lately.
const FALL_DB: f32 = 18.0;
/// And below the quietest it has ever been: a generator that is switched off is no dropout.
const FALL_EVER_DB: f32 = 12.0;
/// A radio that has lost its link gives less than this.
const GONE_DB: f32 = -72.0;
/// The quietest of this many tenths of a second is what the room sounds like.
const LATELY: usize = 40;
const SETTLED: usize = 10;
/// Shorter is a single hole of the block grid.
const SHORTEST: u32 = 2;
/// Longer than this it is no dropout: somebody has turned it off.
const LOST_AFTER: u32 = 10 * BLOCKS;
/// A track that is quieter than this has nothing to lose.
const NOTHING_DB: f32 = -84.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Fall {
    /// Gone and back: first frame and the frame it was back.
    Dropout(u64, u64),
    /// It did not come back in ten seconds, or not before the end.
    Lost(u64),
}

#[derive(Debug)]
pub struct DropWatch {
    size: u32,
    n: u32,
    sum: f64,
    sum_sq: f64,
    at: u64,
    tenth: (f64, u32),
    lately: Vec<f32>,
    next: usize,
    ever: f32,
    last_db: f32,
    /// First frame of the hole, its blocks, and the level above which it is over.
    hole: Option<(u64, u32, f32)>,
}

impl DropWatch {
    pub fn new(sample_rate: u32) -> Self {
        Self {
            size: (sample_rate / BLOCKS).max(1),
            n: 0,
            sum: 0.0,
            sum_sq: 0.0,
            at: 0,
            tenth: (0.0, 0),
            lately: Vec::with_capacity(LATELY),
            next: 0,
            ever: 0.0,
            last_db: -120.0,
            hole: None,
        }
    }

    pub fn push(&mut self, s: f32) -> Option<Fall> {
        self.sum += f64::from(s);
        self.sum_sq += f64::from(s) * f64::from(s);
        self.n += 1;
        self.at += 1;
        if self.n < self.size {
            return None;
        }
        let n = f64::from(self.n);
        // Without a steady offset, which stays when the sound goes.
        let power = (self.sum_sq / n - (self.sum / n).powi(2)).max(0.0);
        (self.n, self.sum, self.sum_sq) = (0, 0.0, 0.0);
        self.block(power)
    }

    fn block(&mut self, power: f64) -> Option<Fall> {
        let db = 10.0 * power.max(1e-12).log10() as f32;
        let from = self.at - u64::from(self.size);
        let before = std::mem::replace(&mut self.last_db, db);
        if let Some((start, blocks, over)) = &mut self.hole {
            if db < *over {
                *blocks += 1;
                if *blocks == LOST_AFTER {
                    let start = *start;
                    self.forget();
                    return Some(Fall::Lost(start));
                }
                return None;
            }
            let (start, blocks) = (*start, *blocks);
            self.hole = None;
            return (blocks >= SHORTEST).then_some(Fall::Dropout(start, from));
        }
        if self.lately.len() >= SETTLED {
            let room = self.lately.iter().copied().fold(0.0, f32::min);
            // At once: a sound that dies away gets there through all the levels between.
            let sudden = before >= room - 3.0 || before - db > FALL_DB;
            let gone = (room - FALL_DB).min(self.ever - FALL_EVER_DB).min(GONE_DB);
            if self.ever > NOTHING_DB && db < gone && sudden {
                self.hole = Some((from, 1, gone + 6.0));
                self.tenth = (0.0, 0);
                return None;
            }
        }
        self.tenth.0 += power;
        self.tenth.1 += 1;
        if self.tenth.1 == BLOCKS / 10 {
            let mean = self.tenth.0 / f64::from(self.tenth.1);
            self.tenth = (0.0, 0);
            let db = 10.0 * mean.max(1e-12).log10() as f32;
            self.ever = self.ever.min(db);
            if self.lately.len() < LATELY {
                self.lately.push(db);
            } else {
                self.lately[self.next] = db;
                self.next = (self.next + 1) % LATELY;
            }
        }
        None
    }

    fn forget(&mut self) {
        self.hole = None;
        self.lately.clear();
        self.next = 0;
        self.ever = 0.0;
    }

    pub fn finish(&mut self) -> Option<Fall> {
        let (start, blocks, _) = self.hole.take()?;
        (blocks > BLOCKS).then_some(Fall::Lost(start))
    }
}
