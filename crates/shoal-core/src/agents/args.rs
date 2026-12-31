use std::{
    collections::BTreeSet,
    ffi::OsString,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};

use super::{AgentHome, AgentSpace, hook_args, mcp_args};
use crate::{
    agent::{Agent, ModelChoice},
    config::{
        Config, Effective, modes,
        permissions::{self, Acting},
    },
    fsutil,
    model::Space,
    paths::Paths,
};

/// The arguments that run agent `name` with `model`, refusing an agent
/// without the template for a value it sets.
pub fn model_args(
    settings: &Effective,
    name: &Agent,
    model: &ModelChoice,
) -> Result<Vec<OsString>> {
    settings
        .launch(name)
        .arguments
        .model_args(model)
        .map_err(|template| missing_template(name, template))
}

fn missing_template(name: &Agent, template: &str) -> anyhow::Error {
    let option = template.trim_end_matches("_args");
    anyhow::anyhow!(
        "cannot start {name} with a configured or requested {option}: set [agents.profiles.{name}] {template}"
    )
}

/// The arguments that give agent `name`, restored in `home`, the system
/// text of `mode` again, which a restored session started without; none
/// for an agent that takes it only in its first message, which its session
/// already has. A mode no config defines anymore gives the default mode's,
/// with a warning, so a restore never waits on config.
pub fn restored_instruction_args(
    (settings, typed_prompts): (&Effective, super::TypedPrompts),
    name: &Agent,
    home: AgentHome<'_>,
    mode: &crate::config::modes::ModeName,
) -> Vec<OsString> {
    match restored_system((settings, typed_prompts), name, home, mode) {
        Ok(system) => (settings.launch(name).arguments)
            .instruction_args(&system)
            .unwrap_or_default(),
        Err(error) => {
            eprintln!("warning: the restored agent is not told its rules: {error:#}");
            Vec::new()
        }
    }
}

/// The rules a restored agent `name` in `home` is told: those of the
/// `mode` it ran in, or of the default mode once that one is gone.
pub fn restored_system(
    (settings, typed_prompts): (&Effective, super::TypedPrompts),
    name: &Agent,
    home: AgentHome<'_>,
    mode: &crate::config::modes::ModeName,
) -> Result<String> {
    home.system((settings, typed_prompts), name, mode)
        .or_else(|error| {
            eprintln!(
                "warning: the restored agent is told the rules of mode {} instead: {error:#}",
                modes::ModeName::DEFAULT
            );
            home.system((settings, typed_prompts), name, &modes::ModeName::DEFAULT)
        })
}

/// Add `options` to `command`, a configured command: before a `--`, after
/// which arguments are the agent's prompt, else at the end.
pub fn insert_options(command: &mut Vec<OsString>, options: Vec<OsString>) {
    let at = command
        .iter()
        .position(|arg| arg == "--")
        .unwrap_or(command.len());
    command.splice(at..at, options);
}

pub(super) fn space_args(
    settings: &Effective,
    name: &Agent,
    space: AgentSpace,
) -> Result<Vec<OsString>> {
    let proxied = settings.proxy(name).is_some();
    let integration = settings.integration(name);
    let mut args = hook_args(integration, space, proxied)?;
    args.extend(mcp_args(integration, &settings.mcp));
    Ok(args)
}

/// The other working directories agent `name` gets: the configured agent
/// directories, so it may read what the tools it runs leave there without a
/// permission prompt, then `extra`, such as the workspaces directories,
/// where it works in the workspaces it splits or coordinates; none for an
/// agent that takes no other working directory.
fn dirs(settings: &Effective, name: &Agent, home: &Path, extra: &[PathBuf]) -> Vec<PathBuf> {
    agent_dirs(settings, home)
        .into_iter()
        .chain(extra.iter().cloned())
        .filter(|directory| takes_dir(settings, name, directory))
        .collect()
}

/// Whether agent `name` takes `directory` as another working directory:
/// through its arguments, or, over ACP, in its session's setup.
fn takes_dir(settings: &Effective, name: &Agent, directory: &Path) -> bool {
    let over_acp = matches!(
        super::agent_integration(settings, name).launch(),
        super::Launch::Acp
    );
    over_acp
        || !settings
            .launch(name)
            .arguments
            .add_dir_args(directory)
            .is_empty()
}

pub fn add_dir_args(settings: &Effective, name: &Agent, directories: &[PathBuf]) -> Vec<OsString> {
    let arguments = &settings.launch(name).arguments;
    directories
        .iter()
        .flat_map(|directory| arguments.add_dir_args(directory))
        .collect()
}

/// The other working directories of agent `name` of `space`, as [`dirs`]
/// gives them under the home `paths` names: the configured agent
/// directories, `extra`, the space's temporary directory where it lies
/// outside them and, where it may change the config, the global config's
/// directory.
pub(super) fn space_dirs(
    settings: &Effective,
    name: &Agent,
    paths: &Paths,
    space: &Space,
    extra: &[PathBuf],
) -> Vec<PathBuf> {
    let canonical = |directory: &PathBuf| {
        std::fs::canonicalize(directory).unwrap_or_else(|_| directory.clone())
    };
    let tmp_dir = (space.tmp_dir.as_ref().map(canonical))
        .filter(|tmp| !extra.iter().any(|held| tmp.starts_with(canonical(held))));
    let extra: Vec<_> = (extra.iter().cloned())
        .chain(tmp_dir)
        .chain(config_dir(settings, space, &paths.config_home))
        .collect();
    dirs(settings, name, &paths.home, &extra)
}

/// The directory of the global config under `config_home`, created when
/// missing, for the agent of `space` when it has no repository and its
/// mode, with the permissions given to it, does not deny `admin`. Such an
/// agent works on its machine as a whole, and `config set` writes the file
/// from the agent's own process, at once or once its request is approved,
/// which a sandbox otherwise keeps out of that directory.
fn config_dir(settings: &Effective, space: &Space, config_home: &Path) -> Option<PathBuf> {
    if space.repository_id().is_some() {
        return None;
    }
    let permissions = permissions::resolve(settings, space.mode.as_ref()).ok()?;
    if permissions.given(&space.narrowing).admin.value == Acting::Deny {
        return None;
    }
    let file = Config::path_in(config_home);
    writable_dir(&file)
        .map_err(|error| eprintln!("warning: the agent may not write its config: {error:#}"))
        .ok()
}

/// The directory of the config file `file`, created when missing and
/// resolved as agents compare paths.
fn writable_dir(file: &Path) -> Result<PathBuf> {
    crate::config_file::refuse_user_config(file)?;
    let directory = file.parent().context("the config file has no directory")?;
    std::fs::create_dir_all(directory)
        .and_then(|()| std::fs::canonicalize(directory))
        .with_context(|| format!("create {}", directory.display()))
}

/// The configured agent directories, `~/` naming a path under `home`,
/// resolved as agents compare paths, each once.
fn agent_dirs(settings: &Effective, home: &Path) -> BTreeSet<PathBuf> {
    settings
        .agents
        .dirs
        .iter()
        .map(|directory| fsutil::home::expand_home(Path::new(directory), home))
        .map(|directory| std::fs::canonicalize(&directory).unwrap_or(directory))
        .collect()
}

#[cfg(test)]
mod tests;
