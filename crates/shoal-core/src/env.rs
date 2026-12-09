//! The environment Shoal gives the processes it starts, and what it reads of
//! its own; [`shoal_protocol::env`] names every variable.
use anyhow::{Result, bail};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::scope_tokens::ScopeToken;
use shoal_refs::BranchName;
use std::{
    collections::BTreeMap,
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
};
use tokio::process::Command;

use crate::{
    model::{ExecutionSpace, PortReservation, RepositoryPart, Space},
    paths::Paths,
    placeholders,
};
pub(crate) use inherited::inherited_port_exports;
pub use inherited::{
    agent_output, inherited_secret_exports, output_setting, own_chat, own_space,
    path_without_secret_tools, without_inherited_secrets, without_secrets, without_shoal_variables,
    workspace_scope,
};
pub use launch::{Launch, hand_down, hands_down, without_own};
pub use shoal_protocol::env::*;

pub mod git;
mod inherited;
mod launch;

/// Private socket and lock descriptors transferred across a managed update.
pub(crate) const DAEMON_HANDOFF: &str = "SHOAL_DAEMON_HANDOFF";

/// The placeholders only a workspace's worktree fills; `{port.` stands for
/// every port's.
const WORKTREE_FIELDS: [&str; 4] = ["{workspace}", "{workspace_path}", "{branch}", "{port."];

/// The placeholders only a space of a repository fills; `{cache.` stands
/// for every cache's.
const REPOSITORY_FIELDS: [&str; 2] = ["{repo}", "{cache."];

/// Render configured values once for `space`, of the repository named
/// `repository_name` or of none, after `tmp_dir`, its temporary directory,
/// as [`TMPDIR`], which `[env]` may override: a workspace's placeholders
/// where it owns a worktree, else `{path}`, the directory it works in, and
/// with a repository `{repo}` and its caches. A variable naming a
/// placeholder the space lacks stays unset, so no value keeps one, such as
/// a session every chat would share. Inserted values are never scanned
/// again, matching the prompt template substitution rules.
pub fn render_configured_environment<P: RepositoryPart>(
    values: &BTreeMap<String, String>,
    space: &Space<P>,
    repository_name: Option<&str>,
    ports: &[PortReservation],
    caches: &BTreeMap<String, PathBuf>,
    tmp_dir: Option<&Path>,
) -> BTreeMap<String, OsString> {
    let (mut fields, lacking) = space_fields(space, repository_name);
    let mut port_values = Vec::new();
    for port in ports {
        port_values.push((format!("{{port.{}}}", port.name), port.port.to_string()));
    }
    fields.extend(
        port_values
            .iter()
            .map(|(name, value)| (name.as_str(), std::ffi::OsStr::new(value))),
    );
    render_environment(&without(values, &lacking), fields, caches, tmp_dir)
}

/// The placeholders `space` fills, and those it lacks: a worktree's, or
/// `{path}`, with `{repo}` when it has a repository.
fn space_fields<'a, P: RepositoryPart>(
    space: &'a Space<P>,
    repository_name: Option<&'a str>,
) -> (Vec<(&'a str, &'a OsStr)>, Vec<&'static str>) {
    if let Some(worktree) = space.worktree() {
        let fields = workspace_fields(
            worktree.directory_name(),
            &worktree.path,
            worktree.branch().map(BranchName::as_str),
            repository_name.unwrap_or_default(),
        );
        return (fields, Vec::new());
    }
    let path = ("{path}", space.workdir.path().as_os_str());
    match repository_name {
        Some(name) => (
            vec![path, ("{repo}", OsStr::new(name))],
            WORKTREE_FIELDS.to_vec(),
        ),
        None => (
            vec![path],
            [WORKTREE_FIELDS.as_slice(), &REPOSITORY_FIELDS].concat(),
        ),
    }
}

/// `values` without the variables whose value names one of `fields`.
fn without(values: &BTreeMap<String, String>, fields: &[&str]) -> BTreeMap<String, String> {
    (values.iter())
        .filter(|(_, value)| !fields.iter().any(|field| value.contains(field)))
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect()
}

/// [`render_configured_environment`] for the seed build of `branch` in
/// `worktree`, whose `{workspace}` is `.seed`, a name no workspace's
/// directory has, so what `[env]` derives from it never clashes with a
/// workspace's.
pub fn render_seed_environment(
    values: &BTreeMap<String, String>,
    worktree: &Path,
    branch: &str,
    repository_name: &str,
    caches: &BTreeMap<String, PathBuf>,
) -> BTreeMap<String, OsString> {
    let fields = workspace_fields(".seed", worktree, Some(branch), repository_name);
    render_environment(values, fields, caches, None)
}

/// The placeholders of a workspace whose directory is named `directory`.
fn workspace_fields<'a>(
    directory: &'a str,
    path: &'a Path,
    branch: Option<&'a str>,
    repository_name: &'a str,
) -> Vec<(&'a str, &'a OsStr)> {
    vec![
        ("{workspace}", OsStr::new(directory)),
        ("{workspace_path}", path.as_os_str()),
        ("{path}", path.as_os_str()),
        ("{repo}", OsStr::new(repository_name)),
        ("{branch}", OsStr::new(branch.unwrap_or_default())),
    ]
}

/// `values` with `fields` and each cache's `{cache.<name>}` filled in, after
/// `TMPDIR` when there is a temporary directory.
fn render_environment(
    values: &BTreeMap<String, String>,
    fields: Vec<(&str, &std::ffi::OsStr)>,
    caches: &BTreeMap<String, PathBuf>,
    tmp_dir: Option<&Path>,
) -> BTreeMap<String, OsString> {
    let cache_keys: Vec<_> = caches
        .iter()
        .map(|(name, directory)| (format!("{{cache.{name}}}"), directory))
        .collect();
    let mut fields = fields;
    fields.extend(
        cache_keys
            .iter()
            .map(|(key, directory)| (key.as_str(), directory.as_os_str())),
    );
    let mut rendered: BTreeMap<_, _> = tmp_dir
        .map(|directory| (TMPDIR.to_owned(), directory.as_os_str().to_owned()))
        .into_iter()
        .collect();
    rendered.extend(
        values
            .iter()
            .map(|(name, value)| (name.clone(), placeholders::render_os(value, &fields))),
    );
    rendered
}

/// Set rendered `[env]` values on `command`, putting a preset's directories
/// first on the PATH it would otherwise get.
pub fn apply_configured(command: &mut Command, values: &BTreeMap<String, OsString>) {
    for (name, value) in values {
        if name == PATH_PREFIX {
            prepend_path(command, value);
        } else {
            command.env(name, value);
        }
    }
}

/// Put the colon-separated `directories` first on the PATH `command` would
/// get, ahead of any directories an earlier step put there. Directories that
/// cannot join a PATH leave it unchanged.
pub fn prepend_path(command: &mut Command, directories: &OsStr) {
    let current = command
        .as_std()
        .get_envs()
        .find(|(name, _)| *name == "PATH")
        .and_then(|(_, value)| value.map(OsStr::to_owned))
        .unwrap_or_else(|| inherited_path().to_owned());
    if let Ok(path) = joined_path(directories, &current) {
        command.env("PATH", path);
    }
}

/// The identity of `space` its hooks, tracked executions and external
/// processes share: the space, the state directory whose daemon recorded
/// it, which their Shoal commands must reach, and a worktree's directory
/// name.
fn space_identity(space: &ExecutionSpace, paths: &Paths) -> BTreeMap<String, OsString> {
    let mut values = BTreeMap::from([
        (SPACE.into(), space.id.clone().into()),
        (STATE_DIR.into(), paths.state.as_os_str().to_owned()),
    ]);
    if space.worktree.is_some() {
        values.insert(WORKSPACE_NAME.into(), space.directory_name().into());
    }
    values
}

/// Give `command`, which [inherits](hand_down) what this process hands
/// down, the identity of the space an execution runs in, without the
/// shell's directive and the port exports this process inherited in `env`,
/// nor, for a space without a worktree, the worktree variables.
pub fn apply_space_identity(
    command: &mut Command,
    space: &ExecutionSpace,
    paths: &Paths,
    env: &Environment,
) {
    hand_down(command.as_std_mut());
    let inherited = match space.worktree {
        Some(_) => inherited_port_exports(env),
        None => not_worktree_identity(env),
    };
    for name in inherited {
        command.env_remove(name);
    }
    command
        .envs(space_identity(space, paths))
        .env_remove(SHELL_DIRECTIVE);
}

/// What an execution's processes get last, so no configured variable
/// replaces or removes it: the scope `token` of its space, and a
/// workspace's path and `ports`.
pub fn execution_environment(
    space: &ExecutionSpace,
    paths: &Paths,
    ports: &[PortReservation],
    token: &ScopeToken,
) -> BTreeMap<String, OsString> {
    let mut values = match space.worktree {
        Some(_) => workspace_environment(space, paths, ports),
        None => BTreeMap::new(),
    };
    values.insert(SCOPE_TOKEN.into(), token.expose().into());
    values
}

/// What the processes of a space without a worktree leave out of `env`,
/// this process's environment: a worktree's variables and port exports,
/// and the execution marker, which a shell Shoal opened in a workspace
/// carries.
fn not_worktree_identity(env: &Environment) -> Vec<OsString> {
    let mut names = inherited_port_exports(env);
    names.extend(
        [
            EXECUTION_ID,
            WORKSPACE_PATH,
            WORKSPACE_NAME,
            RESERVED_PORT_ENV,
        ]
        .map(OsString::from),
    );
    names
}

/// The identity of the chat `chat` for a process Shoal does not track: the
/// chat and the state directory whose daemon recorded it, which the
/// process's Shoal commands must reach.
pub fn chat_environment(chat: &SpaceId, paths: &Paths) -> BTreeMap<String, OsString> {
    BTreeMap::from([
        (SPACE.into(), chat.clone().into()),
        (STATE_DIR.into(), paths.state.as_os_str().to_owned()),
    ])
}

/// The workspace environment, without a scope token or a tracked execution
/// marker.
pub fn workspace_environment(
    space: &ExecutionSpace,
    paths: &Paths,
    ports: &[PortReservation],
) -> BTreeMap<String, OsString> {
    let mut values = space_identity(space, paths);
    values.insert(WORKSPACE_PATH.into(), space.path.as_os_str().to_owned());
    values.insert(
        RESERVED_PORT_ENV.into(),
        ports
            .iter()
            .map(|port| port.env_var.as_str())
            .collect::<Vec<_>>()
            .join(":")
            .into(),
    );
    values.extend(
        ports
            .iter()
            .map(|port| (port.env_var.clone(), port.port.to_string().into())),
    );
    values
}

/// Whether an [`OUTPUT`] setting selects JSON; unset or empty selects text.
pub fn selects_json(setting: Option<&OsStr>) -> Result<bool> {
    match setting.map(OsStr::to_str) {
        None | Some(Some("" | "text")) => Ok(false),
        Some(Some("json")) => Ok(true),
        Some(_) => bail!(
            "{OUTPUT} must be `json` or `text`, not {:?}",
            setting.unwrap_or_default()
        ),
    }
}

#[cfg(test)]
pub(crate) mod tests;
