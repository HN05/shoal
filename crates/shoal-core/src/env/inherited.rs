//! What Shoal reads of the environment a process inherited: the port
//! exports and secrets an enclosing launch handed it, its output setting
//! and the space it runs in.
use std::{
    collections::BTreeMap,
    ffi::{OsStr, OsString},
};

use shoal_ids::space_ids::SpaceId;

use super::{
    Environment, OUTPUT, PORT_PREFIX, PREFIX, PROTECTED, RESERVED_PORT_ENV, SECRET_ENV,
    SECRET_TOOLS, SPACE, WORKSPACE_PATH,
};

/// Whether an inherited variable named in [`RESERVED_PORT_ENV`] may be dropped
/// before launching a command: never the protected set or Shoal's own
/// variables other than port exports.
pub(crate) fn is_port_export(name: &str) -> bool {
    !name.is_empty()
        && !PROTECTED.contains(&name)
        && (!name.starts_with(PREFIX) || name.starts_with(PORT_PREFIX))
}

/// The port variables `env` inherited from an enclosing execution.
pub(crate) fn inherited_port_exports(env: &Environment) -> Vec<OsString> {
    let mut exports: Vec<_> = (env.names())
        .filter(|name| {
            name.to_str()
                .is_some_and(|name| name.starts_with(PORT_PREFIX))
        })
        .map(ToOwned::to_owned)
        .collect();
    if let Some(names) = env.var(RESERVED_PORT_ENV) {
        exports.extend(
            (names.split(':'))
                .filter(|name| is_port_export(name))
                .map(OsString::from),
        );
    }
    exports.sort();
    exports.dedup();
    exports
}

/// The secret variables `env` inherited from an enclosing agent launch.
pub fn inherited_secret_exports(env: &Environment) -> Vec<String> {
    (env.var(SECRET_ENV).unwrap_or_default().split(':'))
        .filter(|name| !name.is_empty() && !PROTECTED.contains(name) && !name.starts_with(PREFIX))
        .map(String::from)
        .collect()
}

/// `env`'s PATH without secret tool launchers, when an enclosing agent
/// launch added any.
pub fn path_without_secret_tools(env: &Environment) -> Option<OsString> {
    let directories: Vec<_> = std::env::split_paths(env.var_os(SECRET_TOOLS)?)
        .filter(|directory| !directory.as_os_str().is_empty())
        .collect();
    std::env::join_paths(std::env::split_paths(env.path()).filter(|entry| {
        !directories
            .iter()
            .any(|directory| crate::fsutil::same_directory(directory, entry))
    }))
    .ok()
}

/// Keep out of `command` the secrets an enclosing agent launch exported to
/// this process, which inherited `env`, and their launchers on its PATH.
pub fn without_inherited_secrets(command: &mut std::process::Command, env: &Environment) {
    for name in inherited_secret_exports(env) {
        command.env_remove(name);
    }
    if let Some(path) = path_without_secret_tools(env) {
        command.env("PATH", path);
    }
}

/// Keep out of `command` the Shoal variables this process inherited in
/// `env`, which describe none of what it starts.
pub fn without_shoal_variables(command: &mut std::process::Command, env: &Environment) {
    for name in env.names() {
        if name.to_string_lossy().starts_with(PREFIX) {
            command.env_remove(name);
        }
    }
}

/// `env` for work another process does on this one's behalf: without the
/// secrets an enclosing agent launch exported, or their launchers on the
/// PATH, so no secret travels through the daemon, and without what this
/// process may not [hand down](super::hands_down). Values that are not
/// UTF-8 stay behind.
pub fn without_secrets(env: &Environment) -> BTreeMap<String, String> {
    let secrets = inherited_secret_exports(env);
    let path = path_without_secret_tools(env);
    env.iter()
        .filter_map(|(name, value)| {
            let value = match (name.to_str()?, &path) {
                ("PATH", Some(path)) => path.as_os_str(),
                _ => value,
            };
            Some((name.to_str()?.to_owned(), value.to_str()?.to_owned()))
        })
        .filter(|(name, _)| !secrets.contains(name) && name != SECRET_ENV && name != SECRET_TOOLS)
        .filter(|(name, _)| super::hands_down(name))
        .collect()
}

/// The [`OUTPUT`] default an agent Shoal launches gets: JSON, unless `env`,
/// this process's environment, carries a nonempty setting, which the agent
/// inherits instead.
pub fn agent_output(env: &Environment) -> Option<(&'static str, &'static str)> {
    agent_output_under(env.var_os(OUTPUT))
}

fn agent_output_under(setting: Option<&OsStr>) -> Option<(&'static str, &'static str)> {
    setting
        .is_none_or(OsStr::is_empty)
        .then_some((OUTPUT, "json"))
}

/// The [`OUTPUT`] setting of `env`, this process's environment, empty when
/// it has none, for a launch that starts in another environment, such as
/// the daemon's, to use in place of that environment's own.
pub fn output_setting(env: &Environment) -> (String, String) {
    (
        OUTPUT.into(),
        env.var(OUTPUT).unwrap_or_default().to_owned(),
    )
}

/// The space whose process inherited `env`, as [`SPACE`] names it.
pub fn own_space(env: &Environment) -> Option<SpaceId> {
    env.nonempty(SPACE).map(|own| SpaceId::from(own.to_owned()))
}

/// The space whose process inherited `env` when it has no worktree, as
/// [`WORKSPACE_PATH`] says: the chat whose agent the process belongs to.
pub fn own_chat(env: &Environment) -> Option<SpaceId> {
    own_space(env).filter(|_| !env.is_nonempty(WORKSPACE_PATH))
}

/// Whether the process that inherited `env`, `scoped` when its requests
/// carry a space's scope, carries a scope other than its own chat's, which
/// names its own workspace, as a scope a starter handed it does.
pub fn workspace_scope(env: &Environment, scoped: bool) -> bool {
    scoped && own_chat(env).is_none()
}

#[cfg(test)]
mod tests;
