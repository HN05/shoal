use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use super::{outlasting, working_set};

/// The working set of the slice `slice` less the active page cache and
/// swap that groups below it left when they ended, which the kernel
/// charges to their parent. `docs/design/protection.md` says why neither
/// counts as live demand.
pub(crate) fn live_working_set(slice: &Path) -> Result<Option<u64>> {
    let (Some(working_set), Some(outlasting)) = (working_set(slice)?, outlasting(slice)?) else {
        return Ok(None);
    };
    let left = outlasting.saturating_sub(live_outlasting(slice)?);
    Ok(Some(working_set.saturating_sub(left)))
}

/// The active page cache and swap the live groups below the slice `slice`
/// hold: each scope's or service's own, and that of the live groups below
/// each slice in it.
fn live_outlasting(slice: &Path) -> Result<u64> {
    groups_below(slice)?.iter().try_fold(0u64, |total, group| {
        let held = match is_slice(group) {
            true => live_outlasting(group)?,
            false => outlasting(group)?.unwrap_or(0),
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
