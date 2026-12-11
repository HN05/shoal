//! Shoal's work against the user's memory limit. On Linux, once the work
//! slice exists, the working set of its live work and how long its tasks
//! stall, together with what the daemon's usage samples count of work
//! outside it; elsewhere, and before the slice exists, what those samples
//! count for every space.
use anyhow::{Context, Result};

use super::{Memory, Stall};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorkLimit {
    pub limit: u64,
    pub sampled: Option<SampledWork>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SampledWork {
    pub all: u64,
    /// What of it runs outside the work slice, as work does whose scope
    /// could not start.
    pub outside_slice: u64,
}

/// The work's memory against its limit, what of it RAM holds, and its
/// stall where the kernel reports it.
pub(super) struct Read {
    pub(super) memory: Memory,
    pub(super) resident: Option<u64>,
    pub(super) stall: Option<Stall>,
}

/// What the work uses: its working set, which its limit counts, and what
/// of that RAM holds, where its reading tells.
struct Used {
    working_set: u64,
    resident: Option<u64>,
}

impl WorkLimit {
    /// Read the work's memory. The swap on disk that paused commands hold,
    /// `set_aside`, counts as unused before the limit caps what is left.
    pub(super) fn read(self, set_aside: u64) -> Result<Read> {
        let slice = slice()?;
        let (used, stall) = self.used(slice)?;
        let working_set = used.working_set.saturating_sub(set_aside);
        Ok(Read {
            memory: self.within(slice).against(working_set),
            resident: used.resident,
            stall,
        })
    }

    /// The limit, lowered to where the kernel throttles `slice`, the work
    /// slice's reading, where that is lower, as under a cap another Shoal
    /// left: the work stalls from there whatever the limit says.
    fn within(self, slice: Option<Slice>) -> Self {
        let throttled = slice.map_or(u64::MAX, |slice| slice.throttled_above);
        Self {
            limit: self.limit.min(throttled),
            ..self
        }
    }

    /// What work uses, and its stall, beside `slice`, the work slice's
    /// reading where it exists: what the slice holds with what the sample
    /// counts outside it, otherwise all the sample counts. Without a current
    /// sample there is no reading, since work outside the slice may hold
    /// any amount.
    fn used(self, slice: Option<Slice>) -> Result<(Used, Option<Stall>)> {
        let sampled = self.sampled.context("no usage sample of Shoal's work")?;
        Ok(match slice {
            Some(slice) => (
                Used {
                    working_set: slice.used.saturating_add(sampled.outside_slice),
                    resident: resident(sampled.outside_slice)
                        .map(|outside| slice.resident.saturating_add(outside)),
                },
                slice.stall,
            ),
            None => (
                Used {
                    working_set: sampled.all,
                    resident: resident(sampled.all),
                },
                None,
            ),
        })
    }

    fn against(self, used: u64) -> Memory {
        Memory {
            total: self.limit,
            available: self.limit.saturating_sub(used),
        }
    }
}

/// What the usage samples count as `memory` of RAM, where they count RAM
/// alone.
fn resident(memory: u64) -> Option<u64> {
    crate::process::usage::RESIDENT.then_some(memory)
}

/// What the work slice holds, and of that in RAM, how long its tasks
/// stall, and above what the kernel throttles them, `u64::MAX` where it
/// never does.
#[derive(Clone, Copy)]
struct Slice {
    used: u64,
    resident: u64,
    stall: Option<Stall>,
    throttled_above: u64,
}

#[cfg(target_os = "linux")]
fn slice() -> Result<Option<Slice>> {
    let Some(group) = crate::process::work_slice::control_group() else {
        return Ok(None);
    };
    let used = crate::process::control_group::live_working_set(&group)
        .context("the work slice's memory")?;
    let Some(used) = used else {
        return Ok(None);
    };
    let swapped = crate::process::control_group::swapped(&group)?;
    let high = crate::process::control_group::memory_high(&group)?;
    Ok(Some(Slice {
        used,
        resident: used.saturating_sub(swapped.unwrap_or(0)),
        stall: super::read_stall(&group.join("memory.pressure"))?,
        throttled_above: high.unwrap_or(u64::MAX),
    }))
}

#[cfg(not(target_os = "linux"))]
fn slice() -> Result<Option<Slice>> {
    Ok(None)
}

#[cfg(test)]
mod tests;
