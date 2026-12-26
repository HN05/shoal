//! Shoal's work against the user's memory limit. On Linux, once the work
//! slice exists, the working set of its live work and how long its tasks
//! stall, together with what the daemon's usage samples count of work
//! outside it; elsewhere, and before the slice exists, what those samples
//! count for every space.
use anyhow::{Context, Result};

use super::{Flow, Memory, Stall};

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

impl SampledWork {
    /// This work with `bytes` more that runs outside the work slice, as a
    /// container's processes that the runtime starts do.
    #[must_use]
    pub fn with_outside(self, bytes: u64) -> Self {
        Self {
            all: self.all.saturating_add(bytes),
            outside_slice: self.outside_slice.saturating_add(bytes),
        }
    }
}

/// The work's memory against its limit, what of it RAM holds in use, and
/// its stall where the kernel reports it.
pub(super) struct Read {
    pub(super) memory: Memory,
    pub(super) in_use: Option<u64>,
    pub(super) stall: Option<Stall>,
    /// Whether the kernel throttles all of the work at its limit, pushing
    /// what the work holds past it to swap: the work slice caps it there
    /// and none of it runs outside the slice.
    pub(super) throttled: bool,
    pub(super) flow: Option<Flow>,
}

/// What the work uses: its working set, which its limit counts, and the
/// RAM its slice holds in use as the machine's reading counts it, none
/// without the slice. Work outside the slice counts as the machine's: its
/// samples count a shared page once per process.
struct Used {
    working_set: u64,
    in_use: Option<u64>,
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
            in_use: used.in_use,
            stall,
            throttled: self.throttled(slice),
            flow: slice.and_then(|slice| slice.flow),
        })
    }

    /// Whether `slice`, the work slice's reading where it exists, throttles
    /// at or below the limit, with no sampled work outside it.
    fn throttled(self, slice: Option<Slice>) -> bool {
        let outside = self.sampled.map_or(0, |sampled| sampled.outside_slice);
        slice.is_some_and(|slice| slice.throttled_above <= self.limit) && outside == 0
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
                    in_use: Some(slice.uncached),
                },
                slice.stall,
            ),
            None => (
                Used {
                    working_set: sampled.all,
                    in_use: None,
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

/// What the work slice holds, and of that besides page cache, how long
/// its tasks stall, and above what the kernel throttles them, `u64::MAX`
/// where it never does.
#[derive(Clone, Copy)]
struct Slice {
    used: u64,
    uncached: u64,
    stall: Option<Stall>,
    throttled_above: u64,
    flow: Option<Flow>,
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
    let Some(uncached) = crate::process::control_group::uncached(&group)? else {
        return Ok(None);
    };
    let high = crate::process::control_group::memory_high(&group)?;
    Ok(Some(Slice {
        used,
        uncached,
        stall: super::read_stall(&group.join("memory.pressure"))?,
        throttled_above: high.unwrap_or(u64::MAX),
        flow: super::flow::of_work(&group),
    }))
}

#[cfg(not(target_os = "linux"))]
fn slice() -> Result<Option<Slice>> {
    Ok(None)
}

#[cfg(test)]
mod tests;
