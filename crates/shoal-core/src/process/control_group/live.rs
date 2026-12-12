use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use super::{active_cache, working_set};

/// The working set of the slice `slice` less the active page cache that
/// groups below it left when they ended, which the kernel charges to their
/// parent. `docs/design/protection.md` says why it counts as reclaimable.
pub(crate) fn live_working_set(slice: &Path) -> Result<Option<u64>> {
    let (Some(working_set), Some(active)) = (working_set(slice)?, active_cache(slice)?) else {
        return Ok(None);
    };
    let left = active.saturating_sub(live_cache(slice)?);
    Ok(Some(working_set.saturating_sub(left)))
}

/// The active page cache the live groups below the slice `slice` hold:
/// each scope's or service's own, and that of the live groups below each
/// slice in it.
fn live_cache(slice: &Path) -> Result<u64> {
    groups_below(slice)?.iter().try_fold(0u64, |total, group| {
        let held = match is_slice(group) {
            true => live_cache(group)?,
            false => active_cache(group)?.unwrap_or(0),
        };
        Ok(total.saturating_add(held))
    })
}

fn is_slice(group: &Path) -> bool {
    group
        .extension()
        .is_some_and(|extension| extension == "slice")
}

/// The control groups directly below `group`, none once it is gone.
fn groups_below(group: &Path) -> Result<Vec<PathBuf>> {
    let entries = match std::fs::read_dir(group) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error).with_context(|| format!("read {}", group.display())),
    };
    let mut below = Vec::new();
    for entry in entries {
        let entry = entry.with_context(|| format!("read {}", group.display()))?;
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            below.push(entry.path());
        }
    }
    Ok(below)
}

#[cfg(test)]
mod tests;
