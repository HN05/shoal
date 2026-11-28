//! Where Shoal's work slice on Linux, [`SLICE`], and the scopes of its work
//! sit in the control-group hierarchy, which processes run in them and
//! what a space's scopes hold.
//! Starting work there and capping the slice's memory belong to `service`.
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use shoal_ids::space_ids::SpaceId;

/// The slice of the user's service manager Shoal's work runs in, which
/// systemd nests in `shoal.slice`.
pub(crate) const SLICE: &str = "shoal-work.slice";

/// What the name of a scope for a space's work starts with, before the
/// space's ID.
pub(crate) const SCOPE_PREFIX: &str = "shoal-";

/// The ID of the space whose work a process runs in the scope of, as its
/// control groups `groups` place it; `None` outside such a scope.
#[cfg(any(target_os = "linux", test))]
pub(crate) fn scope_space(groups: &str) -> Option<&str> {
    let slice = format!("/shoal.slice/{SLICE}/");
    let path = (groups.lines()).find_map(|line| line.strip_prefix("0::"))?;
    let unit = path.split_once(&slice)?.1.split('/').next()?;
    unit_space(unit)
}

/// The ID of the space a scope's `unit` was named for; `None` for a unit
/// not named for a space.
fn unit_space(unit: &str) -> Option<&str> {
    let named = unit.strip_prefix(SCOPE_PREFIX)?.strip_suffix(".scope")?;
    Some(named.rsplit_once('-')?.0)
}

/// The working set of the scopes the work of `space` runs in, as their
/// peaks count it; `None` without the slice or a scope of the space in it.
pub fn space_working_set(space: &SpaceId) -> Result<Option<u64>> {
    let Some(slice) = control_group() else {
        return Ok(None);
    };
    working_set_in(&slice, space)
}

/// The working set of the scopes named for `space` in the slice's control
/// group `slice`; a scope gone while it is read holds nothing.
fn working_set_in(slice: &Path, space: &SpaceId) -> Result<Option<u64>> {
    let entries = match std::fs::read_dir(slice) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error).with_context(|| format!("read {}", slice.display())),
    };
    let mut total = None;
    for entry in entries {
        let entry = entry.with_context(|| format!("read {}", slice.display()))?;
        let name = entry.file_name();
        if name.to_str().and_then(unit_space) != Some(space.as_str()) {
            continue;
        }
        let held = super::control_group::working_set(&entry.path())?;
        total = Some(total.unwrap_or(0u64).saturating_add(held.unwrap_or(0)));
    }
    Ok(total)
}

/// The slice's control group, where the user's service manager keeps it;
/// `None` in a build that leaves the slice to the installed Shoal, whose
/// work runs there.
pub fn control_group() -> Option<PathBuf> {
    if !crate::build::changes_user_files() {
        return None;
    }
    let own = std::fs::read_to_string("/proc/self/cgroup").ok();
    // SAFETY: getuid has no arguments or memory-safety preconditions.
    let manager = manager_group(own.as_deref(), unsafe { libc::getuid() });
    Some(
        PathBuf::from("/sys/fs/cgroup")
            .join(manager)
            .join("shoal.slice")
            .join(SLICE),
    )
}

/// Whether the process `pid` runs in the slice; false once it is gone.
pub fn holds(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/cgroup")).is_ok_and(|groups| in_slice(&groups))
}

/// Whether the control groups `groups` of a process place it in the slice.
fn in_slice(groups: &str) -> bool {
    let slice = format!("/shoal.slice/{SLICE}/");
    (groups.lines())
        .filter_map(|line| line.strip_prefix("0::"))
        .any(|path| path.contains(&slice))
}

/// The control group of user `uid`'s service manager, relative to the
/// hierarchy's root: the part of `own`, this process's control groups, up
/// to it where this process runs below it, as in a terminal or a service,
/// and otherwise where systemd keeps it.
fn manager_group(own: Option<&str>, uid: u32) -> String {
    let manager = format!("user@{uid}.service");
    let below = own
        .and_then(|own| own.lines().find_map(|line| line.strip_prefix("0::/")))
        .and_then(|path| Some(&path[..path.find(&manager)? + manager.len()]));
    below.map_or_else(
        || format!("user.slice/user-{uid}.slice/{manager}"),
        str::to_owned,
    )
}

#[cfg(test)]
mod tests;
