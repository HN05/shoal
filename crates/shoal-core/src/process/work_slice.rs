use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::executions::Tier;

/// The slice of the user's service manager the daemon runs in, with
/// [`SLICE`] beside it.
pub(crate) const SHOAL_SLICE: &str = "shoal.slice";

/// The slice of the user's service manager the agents and their work run
/// in, which systemd nests in [`SHOAL_SLICE`] by its name.
pub(crate) const SLICE: &str = "shoal-work.slice";

/// The slices of [`SLICE`] each tier but the daemon's runs in, which
/// systemd nests in it by their names.
pub(crate) const TIER_SLICES: [(Tier, &str); 2] = [
    (Tier::Agent, "shoal-work-agent.slice"),
    (Tier::Work, "shoal-work-task.slice"),
];

pub(crate) fn tier_slice(tier: Tier) -> Option<&'static str> {
    (TIER_SLICES.iter()).find_map(|(of, slice)| (*of == tier).then_some(*slice))
}

pub(crate) const SCOPE_PREFIX: &str = "shoal-";

#[cfg(any(target_os = "linux", test))]
pub(crate) fn scope_space(groups: &str) -> Option<&str> {
    let slice = format!("/{SHOAL_SLICE}/{SLICE}/");
    let path = (groups.lines()).find_map(|line| line.strip_prefix("0::"))?;
    let (tier, below) = path.split_once(&slice)?.1.split_once('/')?;
    if !TIER_SLICES.iter().any(|(_, slice)| *slice == tier) {
        return None;
    }
    unit_space(below.split('/').next()?)
}

fn unit_space(unit: &str) -> Option<&str> {
    let named = unit.strip_prefix(SCOPE_PREFIX)?.strip_suffix(".scope")?;
    Some(named.rsplit_once('-')?.0)
}

pub fn space_working_set(space: &SpaceId) -> Result<Option<u64>> {
    let Some(slice) = control_group() else {
        return Ok(None);
    };
    working_set_in(&slice, space)
}

/// What of the working set of the scopes of `space` their end frees no RAM
/// of, none outside a slice.
pub fn space_outlasting(space: &SpaceId) -> Result<Option<u64>> {
    let Some(slice) = control_group() else {
        return Ok(None);
    };
    summed_in(&slice, space, super::control_group::outlasting)
}

fn working_set_in(slice: &Path, space: &SpaceId) -> Result<Option<u64>> {
    summed_in(slice, space, super::control_group::working_set)
}

/// The sum of what `read` reads of each scope of `space` in `slice`.
fn summed_in(
    slice: &Path,
    space: &SpaceId,
    read: fn(&Path) -> Result<Option<u64>>,
) -> Result<Option<u64>> {
    let mut total = None;
    for (_, tier) in TIER_SLICES {
        if let Some(held) = scopes_sum(&slice.join(tier), space, read)? {
            total = Some(total.unwrap_or(0u64).saturating_add(held));
        }
    }
    Ok(total)
}

fn scopes_sum(
    group: &Path,
    space: &SpaceId,
    read: fn(&Path) -> Result<Option<u64>>,
) -> Result<Option<u64>> {
    let entries = match std::fs::read_dir(group) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error).with_context(|| format!("read {}", group.display())),
    };
    let mut total = None;
    for entry in entries {
        let entry = entry.with_context(|| format!("read {}", group.display()))?;
        let name = entry.file_name();
        if name.to_str().and_then(unit_space) != Some(space.as_str()) {
            continue;
        }
        let held = read(&entry.path())?;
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
    let manager = manager_group(own.as_deref(), rustix::process::getuid().as_raw());
    Some(
        PathBuf::from("/sys/fs/cgroup")
            .join(manager)
            .join(SHOAL_SLICE)
            .join(SLICE),
    )
}

pub fn holds(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/cgroup")).is_ok_and(|groups| in_slice(&groups))
}

fn in_slice(groups: &str) -> bool {
    let slice = format!("/{SHOAL_SLICE}/{SLICE}/");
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
