//! What a control group's memory and CPU files report on Linux's unified
//! hierarchy. A group that is gone, as a scope once its last process has,
//! reads as `None`.
use std::{path::Path, time::Duration};

use anyhow::{Context, Result};

#[cfg(any(target_os = "linux", test))]
mod live;
#[cfg(target_os = "linux")]
pub(crate) use live::live_working_set;

pub fn working_set(group: &Path) -> Result<Option<u64>> {
    let Some(current) = read(group, "memory.current")? else {
        return Ok(None);
    };
    let Some(stat) = read(group, "memory.stat")? else {
        return Ok(None);
    };
    // Without swap accounting the file is missing.
    let swap = read(group, "memory.swap.current")?;
    working_set_from(&current, &stat, swap.as_deref()).map(Some)
}

/// What `group` holds in memory besides page cache and reclaimable slab,
/// which the machine's available memory counts. Shared memory, such as
/// tmpfs, stays in: the kernel files it as cache, but cannot drop it.
pub fn uncached(group: &Path) -> Result<Option<u64>> {
    let Some(current) = read(group, "memory.current")? else {
        return Ok(None);
    };
    let Some(stat) = read(group, "memory.stat")? else {
        return Ok(None);
    };
    uncached_from(&current, &stat).map(Some)
}

pub fn resident(group: &Path) -> Result<Option<u64>> {
    let Some(current) = read(group, "memory.current")? else {
        return Ok(None);
    };
    let Some(stat) = read(group, "memory.stat")? else {
        return Ok(None);
    };
    working_set_from(&current, &stat, None).map(Some)
}

/// The active page cache of `group`, which outlasts its processes: their
/// end frees none of it, and the machine's available memory counts it
/// already.
pub fn active_cache(group: &Path) -> Result<Option<u64>> {
    let Some(stat) = read(group, "memory.stat")? else {
        return Ok(None);
    };
    field(&stat, "active_file").map(Some)
}

/// What of `group`'s working set its processes' end frees no RAM of: what
/// it holds in swap and its active page cache.
pub fn outlasting(group: &Path) -> Result<Option<u64>> {
    let Some(cache) = active_cache(group)? else {
        return Ok(None);
    };
    Ok(Some(cache.saturating_add(swapped(group)?.unwrap_or(0))))
}

pub fn swapped(group: &Path) -> Result<Option<u64>> {
    read(group, "memory.swap.current")?
        .map(|swap| number(&swap))
        .transpose()
}

pub fn freeze(group: &Path, frozen: bool) -> Result<bool> {
    write(group, "cgroup.freeze", if frozen { "1" } else { "0" })
}

/// Have the kernel reclaim `bytes` of the control group `group`'s memory,
/// which pushes what it holds to swap, returning whether the group was
/// there. Reclaiming less than asked is no failure: a frozen group's pages
/// go as far as swap has room.
pub fn reclaim(group: &Path, bytes: u64) -> Result<bool> {
    match write(group, "memory.reclaim", &bytes.to_string()) {
        Err(error) if partial_reclaim(&error) => Ok(true),
        written => written,
    }
}

/// Whether `error` says the kernel reclaimed less than asked, which it
/// reports as `EAGAIN`.
fn partial_reclaim(error: &anyhow::Error) -> bool {
    (error.downcast_ref::<std::io::Error>())
        .is_some_and(|error| error.kind() == std::io::ErrorKind::WouldBlock)
}

/// How many processes of the control group `group`, and of the groups
/// below it, any OOM killer killed.
pub fn oom_kills(group: &Path) -> Result<Option<u64>> {
    let Some(events) = read(group, "memory.events")? else {
        return Ok(None);
    };
    field(&events, "oom_kill").map(Some)
}

/// The CPU time a run used since it started.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CpuTime {
    pub total: Duration,
    /// What of it was spent in user mode, none where nothing tells that apart.
    pub user: Option<Duration>,
}

/// The CPU time the processes of the control group `group`, and of the
/// groups below it, used since it was made.
pub fn cpu_time(group: &Path) -> Result<Option<CpuTime>> {
    let Some(stat) = read(group, "cpu.stat")? else {
        return Ok(None);
    };
    let micros = |name| field(&stat, name).map(Duration::from_micros);
    Ok(Some(CpuTime {
        total: micros("usage_usec")?,
        user: micros("user_usec").ok(),
    }))
}

/// The memory above which the kernel throttles the control group `group`
/// and reclaims its memory, `u64::MAX` for a group it never throttles.
pub fn memory_high(group: &Path) -> Result<Option<u64>> {
    let Some(high) = read(group, "memory.high")? else {
        return Ok(None);
    };
    match high.trim() {
        "max" => Ok(Some(u64::MAX)),
        _ => number(&high).map(Some),
    }
}

fn read(group: &Path, name: &str) -> Result<Option<String>> {
    let path = group.join(name);
    match std::fs::read_to_string(&path) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(|| format!("read {}", path.display())),
    }
}

fn write(group: &Path, name: &str, value: &str) -> Result<bool> {
    let path = group.join(name);
    match std::fs::write(&path, value) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error).with_context(|| format!("write {}", path.display())),
    }
}

/// A control group's working set: its `memory.current`, `current`, less
/// the inactive page cache `memory.stat`'s `stat` reports, with its
/// `memory.swap.current`, `swap`. Active cache stays in, since reclaiming
/// what the work keeps re-reading stalls it. Shared memory sits on the
/// anonymous lists, so it is never inactive file cache.
fn working_set_from(current: &str, stat: &str, swap: Option<&str>) -> Result<u64> {
    let inactive = field(stat, "inactive_file")?;
    let swapped = swap.map_or(Ok(0), number)?;
    Ok(number(current)?
        .saturating_sub(inactive)
        .saturating_add(swapped))
}

fn uncached_from(current: &str, stat: &str) -> Result<u64> {
    let cache = field(stat, "active_file")?.saturating_add(field(stat, "inactive_file")?);
    // A kernel too old to report reclaimable slab reads it as none.
    let slab = optional_field(stat, "slab_reclaimable")?.unwrap_or(0);
    Ok(number(current)?.saturating_sub(cache.saturating_add(slab)))
}

fn field(text: &str, name: &str) -> Result<u64> {
    optional_field(text, name)?
        .with_context(|| format!("missing {name} in a control group's reading"))
}

fn optional_field(text: &str, name: &str) -> Result<Option<u64>> {
    (text.lines())
        .find_map(|line| line.strip_prefix(name)?.strip_prefix(' '))
        .map(number)
        .transpose()
}

fn number(text: &str) -> Result<u64> {
    (text.trim().parse()).with_context(|| format!("invalid control group reading {text:?}"))
}

#[cfg(test)]
mod tests;
