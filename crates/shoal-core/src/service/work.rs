//! Starting Shoal's work in its slice on Linux, which
//! [`crate::process::work_slice`] locates, and capping the slice's memory: an
//! execution wrapper starts the command of an agent, a CI job, a demo or a
//! setup in a scope of its own there, wherever the wrapper runs, such as in
//! a terminal host's place, so the command keeps that terminal while the
//! slice holds its memory. The daemon, places, workers and wrappers stay out of it.
//! A scope for a space's work is named for the space, so what its command
//! leaves running there stays the space's once the command has ended.
//! Where no scope can start, as without a user bus or before systemd 254,
//! and in a build that leaves the user's files to the installed Shoal, the
//! command starts directly.
use std::ffi::OsString;

use shoal_ids::space_ids::SpaceId;
use tokio::sync::OnceCell;

use crate::process::work_slice::{SCOPE_PREFIX, SLICE};

/// The launcher [`launcher`] found, unset until it first runs.
static LAUNCHER: OnceCell<Vec<OsString>> = OnceCell::const_new();

/// The command a work command starts through to run in a scope of its own
/// in [`SLICE`]; empty, which starts it directly, where no scope can start.
/// The first call in a process finds it, and later ones return the same.
pub async fn launcher() -> &'static [OsString] {
    LAUNCHER
        .get_or_init(|| async {
            if !crate::build::changes_user_files() {
                return Vec::new();
            }
            (super::scope::launcher(Some(SLICE)).await).unwrap_or_default()
        })
        .await
}

/// `command`, whose environment and directory are set, started through
/// `launcher` instead, which [`launcher`] gives, in a scope named for
/// `space` when it does the space's work: with the same arguments,
/// environment and directory, and the bus variables its environment sets
/// given back to it after the launcher reached the user's service manager
/// with this process's. Its standard streams and hooks are set after.
pub fn launched(
    command: tokio::process::Command,
    launcher: &[OsString],
    space: Option<&SpaceId>,
) -> tokio::process::Command {
    if launcher.is_empty() {
        return command;
    }
    let launcher = named(launcher, space.and_then(scope_unit));
    let own = command.as_std();
    let set = |name: &str| {
        (own.get_envs())
            .find(|(variable, _)| *variable == name)
            .map(|(_, value)| value.map(ToOwned::to_owned))
    };
    let restore = super::scope::restore_bus(&launcher, set);
    let mut argv = launcher.iter().chain(&restore);
    let mut through = tokio::process::Command::new(argv.next().expect("a launcher has a program"));
    through
        .args(argv)
        .arg(own.get_program())
        .args(own.get_args());
    for (name, value) in own.get_envs() {
        match value {
            Some(value) => through.env(name, value),
            None => through.env_remove(name),
        };
    }
    if let Some(directory) = own.get_current_dir() {
        through.current_dir(directory);
    }
    through
}

/// `launcher` naming the scope it starts `unit`, before the `--` that
/// ends its options; unchanged without a unit, or for a launcher whose
/// options end with no `--`, which starts no scope of Shoal's.
fn named(launcher: &[OsString], unit: Option<String>) -> Vec<OsString> {
    let ends_options = |(end, _): &(&OsString, &[OsString])| *end == "--";
    let split = launcher.split_last().filter(ends_options);
    let (Some((end, options)), Some(_)) = (split, &unit) else {
        return launcher.to_vec();
    };
    let unit = unit.map(|unit| OsString::from(format!("--unit={unit}")));
    (options.iter().cloned())
        .chain(unit)
        .chain([end.clone()])
        .collect()
}

/// The unit of a new scope for the work of `space`, named for it and
/// unique, so a command started while an earlier one's scope remains gets
/// its own; `None` for an ID a unit's name cannot hold, whose work runs in
/// a scope systemd names.
fn scope_unit(space: &SpaceId) -> Option<String> {
    let id = space.as_str();
    let fits = (id.bytes()).all(|byte| byte.is_ascii_alphanumeric() || byte == b'-');
    let run = uuid::Uuid::new_v4().simple();
    fits.then(|| format!("{SCOPE_PREFIX}{id}-{run}.scope"))
}

/// What the slice's memory may reach: above `high` the kernel throttles
/// and reclaims its work, and above `max` its OOM killer kills a process of
/// it, inside the slice only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cap {
    pub high: u64,
    pub max: u64,
}

impl Cap {
    /// The cap of a `limit` in bytes: throttled from the limit, killed only
    /// a twentieth above it, so throttling keeps work below the limit and
    /// kills are a last resort.
    pub fn of(limit: u64) -> Self {
        Self {
            high: limit,
            max: limit.saturating_add(limit / 20),
        }
    }
}

/// Cap the slice's memory at `cap`, or lift its cap without one, unless it
/// has that cap already, until the next boot or change: the user's service
/// manager keeps it for the slice while nothing runs there, so work started
/// later takes it too. Whether the slice had another cap, which it changed.
pub async fn cap_memory(cap: Option<Cap>) -> anyhow::Result<bool> {
    use super::control::{command, query};
    use crate::tools::Tool;
    let properties = properties(cap);
    let current = query(
        Tool::Systemctl,
        &["--user", "show", "--property=MemoryHigh,MemoryMax", SLICE],
    )
    .await?;
    if properties
        .iter()
        .all(|property| current.lines().any(|line| line == property))
    {
        return Ok(false);
    }
    let mut args = vec!["--user", "set-property", "--runtime", SLICE];
    args.extend(properties.iter().map(String::as_str));
    command(Tool::Systemctl, &args, true).await?;
    Ok(true)
}

/// The slice's properties that give it `cap`, as `systemctl show` prints
/// them and `set-property` takes them.
fn properties(cap: Option<Cap>) -> [String; 2] {
    let value = |bytes: Option<u64>| bytes.map_or_else(|| "infinity".to_owned(), |b| b.to_string());
    [
        format!("MemoryHigh={}", value(cap.map(|cap| cap.high))),
        format!("MemoryMax={}", value(cap.map(|cap| cap.max))),
    ]
}

#[cfg(test)]
mod tests;
