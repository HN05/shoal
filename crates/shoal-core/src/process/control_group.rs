//! What a control group's memory files report on Linux's unified
//! hierarchy. A group that is gone, as a scope once its last process has,
//! reads as `None`.
use std::path::Path;

use anyhow::{Context, Result};

/// The working set of the control group `group`: what it holds and swapped
/// out, with the page cache it keeps using, as `working_set_from` counts.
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

/// How many processes of the control group `group`, and of the groups
/// below it, any OOM killer killed.
pub fn oom_kills(group: &Path) -> Result<Option<u64>> {
    let Some(events) = read(group, "memory.events")? else {
        return Ok(None);
    };
    field(&events, "oom_kill").map(Some)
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

/// The file `name` of the control group `group`, `None` once it is gone.
fn read(group: &Path, name: &str) -> Result<Option<String>> {
    let path = group.join(name);
    match std::fs::read_to_string(&path) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(|| format!("read {}", path.display())),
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

/// The value of the key `name` in a flat keyed file's `text`.
fn field(text: &str, name: &str) -> Result<u64> {
    let value = (text.lines())
        .find_map(|line| line.strip_prefix(name)?.strip_prefix(' '))
        .with_context(|| format!("missing {name} in a control group's memory reading"))?;
    number(value)
}

fn number(text: &str) -> Result<u64> {
    (text.trim().parse()).with_context(|| format!("invalid memory reading {text:?}"))
}

#[cfg(test)]
mod tests;
