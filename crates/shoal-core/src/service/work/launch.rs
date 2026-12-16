//! A scope for a space's work is named for the space, so what its command
//! leaves running there stays the space's once the command has ended.
use std::ffi::OsString;

use shoal_ids::space_ids::SpaceId;
use shoal_protocol::executions::Tier;
use tokio::sync::OnceCell;

use crate::{
    env::Environment,
    process::work_slice::{SCOPE_PREFIX, tier_slice},
};

static AGENT_LAUNCHER: OnceCell<Vec<OsString>> = OnceCell::const_new();

static WORK_LAUNCHER: OnceCell<Vec<OsString>> = OnceCell::const_new();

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

fn named(launcher: &[OsString], unit: Option<String>) -> Vec<OsString> {
    let unit = unit.map(|unit| OsString::from(format!("--unit={unit}")));
    with_options(launcher, unit)
}

/// `launcher` with the scope it starts limited to `cores` of CPU time, as
/// one with no scope stays.
pub fn with_cpu_quota(launcher: &[OsString], cores: u32) -> Vec<OsString> {
    let percent = u64::from(cores) * 100;
    with_options(launcher, [format!("--property=CPUQuota={percent}%").into()])
}

/// `launcher` with `options` before the `--` that ends its own, or as it
/// is without one.
fn with_options(
    launcher: &[OsString],
    options: impl IntoIterator<Item = OsString>,
) -> Vec<OsString> {
    let ends_options = |(end, _): &(&OsString, &[OsString])| *end == "--";
    let Some((end, own)) = launcher.split_last().filter(ends_options) else {
        return launcher.to_vec();
    };
    (own.iter().cloned())
        .chain(options)
        .chain([end.clone()])
        .collect()
}

/// Each unit's name is unique, so a command started while an earlier one's
/// scope remains gets its own.
fn scope_unit(space: &SpaceId) -> Option<String> {
    let id = space.as_str();
    let fits = (id.bytes()).all(|byte| byte.is_ascii_alphanumeric() || byte == b'-');
    let run = uuid::Uuid::new_v4().simple();
    fits.then(|| format!("{SCOPE_PREFIX}{id}-{run}.scope"))
}

#[cfg(test)]
mod tests;
