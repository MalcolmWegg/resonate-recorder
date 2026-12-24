//! Which Windows driver blocks the computer longest (`docs/RELIABILITY_AND_DPC.md` §2.4).
//! Reads the kernel's own DPC and interrupt events and adds them up per driver. Only the
//! arithmetic is here; the measuring needs Windows and lives in the desktop app.

use std::collections::{BTreeMap, HashMap, VecDeque};

use serde::{Deserialize, Serialize};

/// Shorter blocks do not disturb a recording.
pub const BLOCK_LIMIT_US: u64 = 500;
/// The operator needs the worst ones, not a list.
pub const MOST_DRIVERS: usize = 5;
/// The `PerfInfo` event class of the Windows kernel.
pub const PERF_INFO_GUID: u128 = 0xce1dbfb4_137e_4da6_87b0_3f59aa102cbc;

/// No driver is as large; an address further away belongs to something that is not in the list.
const LARGEST_DRIVER: u64 = 512 * 1024 * 1024;
/// Windows itself gives up long before a driver blocks for this long: a broken time stamp.
const NOT_CREDIBLE_SECS: u64 = 10;
/// Limits that keep the memory small whatever Windows sends.
const MOST_ROUTINES: usize = 20_000;
const MOST_CPUS: usize = 2_048;
const REMEMBERED_PER_CPU: usize = 256;

/// A piece of driver code that ran while everything else on that processor had to wait.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KernelBlock {
    /// Address of the driver code.
    pub routine: u64,
    /// In ticks of the performance counter.
    pub start: i64,
    pub end: i64,
}

/// `opcode`, time stamp and data of a `PerfInfo` event of 64-bit Windows. `None` = another kind.
pub fn parse_kernel_event(opcode: u8, time_stamp: i64, data: &[u8]) -> Option<KernelBlock> {
    // Interrupt, DPC, timer DPC, message-signalled interrupt. Not 66, the threaded DPC: it can
    // be interrupted by any thread, so its length says nothing.
    if !matches!(opcode, 67..=69 | 50) {
        return None;
    }
    let start = i64::from_le_bytes(data.get(..8)?.try_into().ok()?);
    let routine = u64::from_le_bytes(data.get(8..16)?.try_into().ok()?);
    (time_stamp >= start).then_some(KernelBlock {
        routine,
        start,
        end: time_stamp,
    })
}

/// Load address and name of every driver.
#[derive(Debug, Default)]
pub struct LoadedDrivers(BTreeMap<u64, String>);

impl LoadedDrivers {
    pub fn add(&mut self, base: u64, name: String) {
        // Windows hides the addresses (zero) from programs that may not see them.
        if base != 0 {
            self.0.insert(base, name);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn at(&self, address: u64) -> Option<&str> {
        let (base, name) = self.0.range(..=address).next_back()?;
        (address - base < LARGEST_DRIVER).then_some(name.as_str())
    }
}

#[derive(Debug, Default, Clone, Copy)]
struct Tally {
    count: u64,
    over_limit: u64,
    total: u64,
    longest: u64,
}

/// Adds the events up as they come in.
#[derive(Debug)]
pub struct BlockTally {
    ticks_per_sec: u64,
    routines: HashMap<u64, Tally>,
    /// Per processor: start and length of what has ended lately.
    ended: Vec<VecDeque<(i64, u64)>>,
    events: u64,
}

impl BlockTally {
    pub fn new(ticks_per_sec: u64) -> Self {
        Self {
            ticks_per_sec: ticks_per_sec.max(1),
            routines: HashMap::new(),
            ended: Vec::new(),
            events: 0,
        }
    }

    pub fn add(&mut self, cpu: usize, block: KernelBlock) {
        let longest = self.ticks_per_sec.saturating_mul(NOT_CREDIBLE_SECS);
        let length = match u64::try_from(block.end.saturating_sub(block.start)) {
            Ok(l) if l < longest => l,
            _ => return,
        };
        self.events += 1;
        let own = length.saturating_sub(self.interrupted_for(cpu, block.start, length));
        // An address of its own for what does not fit any more.
        let known = self.routines.contains_key(&block.routine);
        let key = if known || self.routines.len() < MOST_ROUTINES {
            block.routine
        } else {
            0
        };
        let limit = self.ticks_per_sec.saturating_mul(BLOCK_LIMIT_US) / 1_000_000;
        let t = self.routines.entry(key).or_default();
        t.count += 1;
        t.over_limit += u64::from(own >= limit);
        t.total = t.total.saturating_add(own);
        t.longest = t.longest.max(own);
    }

    /// An interrupt can cut into a DPC. Its time is its own and must not be blamed on the
    /// driver it interrupted. It ends first, so it has been counted already.
    fn interrupted_for(&mut self, cpu: usize, start: i64, length: u64) -> u64 {
        if cpu >= MOST_CPUS {
            return 0;
        }
        if self.ended.len() <= cpu {
            self.ended.resize_with(cpu + 1, VecDeque::new);
        }
        let Some(ended) = self.ended.get_mut(cpu) else {
            return 0;
        };
        let mut inside = 0u64;
        while let Some(&(s, len)) = ended.back() {
            if s < start {
                break;
            }
            inside = inside.saturating_add(len);
            ended.pop_back();
        }
        if ended.len() >= REMEMBERED_PER_CPU {
            ended.pop_front();
        }
        ended.push_back((start, length));
        inside
    }

    /// The worst first. Drivers below the limit are counted, not listed, except the longest.
    pub fn report(&self, drivers: &LoadedDrivers, secs: u32, events_lost: u64) -> DriverReport {
        let mut by_name: HashMap<&str, Tally> = HashMap::new();
        for (address, t) in &self.routines {
            let sum = by_name
                .entry(drivers.at(*address).unwrap_or(UNKNOWN_DRIVER))
                .or_default();
            sum.count += t.count;
            sum.over_limit += t.over_limit;
            sum.total = sum.total.saturating_add(t.total);
            sum.longest = sum.longest.max(t.longest);
        }
        let mut rows: Vec<(&str, Tally)> = by_name.into_iter().collect();
        rows.sort_by(|(a_name, a), (b_name, b)| {
            (b.longest, b.total)
                .cmp(&(a.longest, a.total))
                .then_with(|| a_name.cmp(b_name))
        });
        rows.truncate(MOST_DRIVERS);
        DriverReport {
            secs,
            events: self.events,
            events_lost,
            drivers: rows
                .into_iter()
                .map(|(name, t)| DriverBlocks {
                    driver: name.to_owned(),
                    longest_us: self.micros(t.longest),
                    over_limit: t.over_limit,
                    count: t.count,
                })
                .collect(),
        }
    }

    fn micros(&self, ticks: u64) -> u64 {
        let us = u128::from(ticks) * 1_000_000 / u128::from(self.ticks_per_sec);
        u64::try_from(us).unwrap_or(u64::MAX)
    }
}

/// Name for code that belongs to no driver in the list.
pub const UNKNOWN_DRIVER: &str = "unknown driver";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DriverBlocks {
    pub driver: String,
    pub longest_us: u64,
    /// How often it blocked for `BLOCK_LIMIT_US` or longer.
    pub over_limit: u64,
    pub count: u64,
}

/// At most `MOST_DRIVERS`, the longest block first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DriverReport {
    pub secs: u32,
    pub events: u64,
    /// Windows could not hand these over in time.
    pub events_lost: u64,
    pub drivers: Vec<DriverBlocks>,
}

impl DriverReport {
    /// It comes from a file, so nothing in it is taken for granted.
    pub fn is_plausible(&self) -> bool {
        self.secs <= 3_600
            && self.drivers.len() <= MOST_DRIVERS
            && self.drivers.iter().all(|d| {
                let name = d.driver.chars().count();
                (1..=100).contains(&name)
                    && !d.driver.chars().any(char::is_control)
                    && d.over_limit <= d.count
                    && d.count <= self.events
            })
    }
}

#[cfg(test)]
#[path = "etw_dpc_tests.rs"]
mod tests;
