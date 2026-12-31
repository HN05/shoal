use std::{
    collections::BTreeMap,
    ffi::{OsStr, OsString},
};

use shoal_ids::space_ids::SpaceId;

use super::{
    Environment, OUTPUT, PORT_PREFIX, PREFIX, PROTECTED, RESERVED_PORT_ENV, SECRET_ENV,
    SECRET_TOOLS, SPACE, WORKSPACE_PATH,
};

pub(crate) fn is_port_export(name: &str) -> bool {
    !name.is_empty()
        && !PROTECTED.contains(&name)
        && (!name.starts_with(PREFIX) || name.starts_with(PORT_PREFIX))
}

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

pub fn inherited_secret_exports(env: &Environment) -> Vec<String> {
    (env.var(SECRET_ENV).unwrap_or_default().split(':'))
        .filter(|name| !name.is_empty() && !PROTECTED.contains(name) && !name.starts_with(PREFIX))
        .map(String::from)
        .collect()
}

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

pub fn without_inherited_secrets(command: &mut std::process::Command, env: &Environment) {
    for name in inherited_secret_exports(env) {
        command.env_remove(name);
    }
    if let Some(path) = path_without_secret_tools(env) {
        command.env("PATH", path);
    }
}

pub fn without_shoal_variables(command: &mut std::process::Command, env: &Environment) {
    for name in env.names() {
        if name.to_string_lossy().starts_with(PREFIX) {
            command.env_remove(name);
        }
    }
}

/// No secret travels through the daemon.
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

pub fn agent_output(env: &Environment) -> Option<(&'static str, &'static str)> {
    agent_output_under(env.var_os(OUTPUT))
}

fn agent_output_under(setting: Option<&OsStr>) -> Option<(&'static str, &'static str)> {
    setting
        .is_none_or(OsStr::is_empty)
        .then_some((OUTPUT, "json"))
}

pub fn output_setting(env: &Environment) -> (String, String) {
    (
        OUTPUT.into(),
        env.var(OUTPUT).unwrap_or_default().to_owned(),
    )
}

pub fn own_space(env: &Environment) -> Option<SpaceId> {
    env.nonempty(SPACE).map(|own| SpaceId::from(own.to_owned()))
}

/// The space of a process in a space without a worktree of its own.
pub fn own_space_without_worktree(env: &Environment) -> Option<SpaceId> {
    own_space(env).filter(|_| !env.is_nonempty(WORKSPACE_PATH))
}

/// The space of a process in a workspace, which holds its scope wherever its
/// directory has moved.
pub fn own_workspace(env: &Environment) -> Option<SpaceId> {
    own_space(env).filter(|_| env.is_nonempty(WORKSPACE_PATH))
}

pub fn workspace_scope(env: &Environment, scoped: bool) -> bool {
    scoped && own_space_without_worktree(env).is_none()
}

#[cfg(test)]
mod tests;
