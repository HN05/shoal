//! Starting Shoal's work in a scope of its own in its tier's slice of the
//! work slice: an execution wrapper starts the command of an agent, a CI
//! job, a demo or a setup there, wherever the wrapper runs, such as in a
//! terminal host's place, so the command keeps that terminal while the
//! slice holds its memory. The daemon, places, workers and wrappers stay
//! out of it.
//! A scope for a space's work is named for the space, so what its command
//! leaves running there stays the space's once the command has ended.
//! Where no scope can start, as without a user bus or before systemd 254,
//! and in a build that leaves the user's files to the installed Shoal, the
//! command starts directly.
use std::ffi::OsString;

use shoal_ids::space_ids::SpaceId;
use shoal_protocol::executions::Tier;
use tokio::sync::OnceCell;

use crate::{
    env::Environment,
    process::work_slice::{SCOPE_PREFIX, tier_slice},
};

/// The launcher [`launcher`] found for the agents' tier, unset until it
/// first runs for it.
static AGENT_LAUNCHER: OnceCell<Vec<OsString>> = OnceCell::const_new();

/// The launcher [`launcher`] found for the work's tier, unset until it
/// first runs for it.
static WORK_LAUNCHER: OnceCell<Vec<OsString>> = OnceCell::const_new();

/// The command a command of `tier` starts through to run in a scope of its
/// own in its tier's slice; empty, which starts it directly, for the
/// daemon's tier and where no scope can start from this process, which
/// inherited `env`. The first call for a tier in a process finds it, and
/// later ones return the same.
pub async fn launcher(tier: Tier, env: &Environment) -> &'static [OsString] {
    let found = match tier {
        Tier::Daemon => return &[],
        Tier::Agent => &AGENT_LAUNCHER,
        Tier::Work => &WORK_LAUNCHER,
    };
    found
        .get_or_init(|| async {
            if !crate::build::changes_user_files() {
                return Vec::new();
            }
            let found = crate::service::scope::launcher((tier_slice(tier), None), env).await;
            found.unwrap_or_default()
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
    let restore = crate::service::scope::restore_bus(&launcher, set);
    let mut argv = launcher.iter().chain(&restore);
    let mut through = tokio::process::Command::new(argv.next().expect("a launcher has a program"));
    crate::env::hand_down(through.as_std_mut());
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

#[cfg(test)]
mod tests;
