//! The environment variables Shoal reads or exports. Every `SHOAL_*` name
//! lives here, so that every process Shoal runs agrees on them.
use std::{
    collections::BTreeMap,
    ffi::{OsStr, OsString},
    path::PathBuf,
};

use anyhow::{Context as _, Result, ensure};

mod environment;
mod inherited;
mod scope;

pub use environment::Environment;
pub use inherited::inherited_path;
pub use scope::inherited_scope;

pub const PREFIX: &str = "SHOAL_";

/// Overrides the state directory; also isolates the daemon socket.
pub const STATE_DIR: &str = "SHOAL_STATE_DIR";
/// The plan the place a host opens for a recorded space hands its worker;
/// removed at startup.
pub const PLACE_PLAN: &str = "SHOAL_PLACE_PLAN";
/// The agent queue entry whose slot a launched agent takes over when it
/// registers; passed to launch workers and removed at startup.
pub const QUEUE_ENTRY: &str = "SHOAL_QUEUE_ENTRY";
/// Set on a chat that runs in a place Shoal opened for it, which the chat
/// records as its own so its removal closes the place; removed at startup.
pub const OPENED_CHAT_PLACE: &str = "SHOAL_OPENED_CHAT_PLACE";
/// Set on the command a detached zmx session's shell runs, which ends the
/// session once its agent or workspace shell has run; removed at startup.
pub const ENDS_SESSION: &str = "SHOAL_ENDS_SESSION";
/// The terminal host whose session a process runs in, attached in a place
/// of another host whose variables it keeps: Shoal there takes that place
/// for its own, and the session for where other terminals attach.
pub const NESTED_SESSION: &str = "SHOAL_NESTED_SESSION";
/// Set on the image an execution wrapper replaces itself with to become
/// responsible for macOS privacy access; removed at startup.
#[cfg(target_os = "macos")]
pub const RESPONSIBILITY_CLAIMED: &str = "SHOAL_RESPONSIBILITY_CLAIMED";
/// The path a wrapper that replaced itself with a release copy was started
/// through, which the copy takes as its own; removed at startup.
pub const RELEASE_INVOKED: &str = "SHOAL_RELEASE_INVOKED";
/// The identity, as JSON, of the file at [`RELEASE_INVOKED`] when the wrapper
/// replaced itself, so the copy sees an upgrade that came after; removed at
/// startup.
pub const RELEASE_INVOKED_IDENTITY: &str = "SHOAL_RELEASE_INVOKED_IDENTITY";
/// Colon-separated descriptors of the release copy locks a wrapper holds,
/// which it keeps open across replacing itself; removed at startup.
pub const RELEASE_LOCKS: &str = "SHOAL_RELEASE_LOCKS";
/// The ID of the space, a workspace or a chat, every process Shoal starts
/// runs in.
pub const SPACE: &str = "SHOAL_SPACE";
/// Cooperative workspace scope for tracked or externally launched processes.
pub const SCOPE_TOKEN: &str = "SHOAL_SCOPE_TOKEN";
/// Execution marker used to discover owned processes during recovery.
pub const EXECUTION_ID: &str = "SHOAL_EXECUTION_ID";
/// Set for the processes of a `shoal run` command that holds an admission,
/// whose own `shoal run` commands take none: its reads count what they
/// hold, and waiting for memory it holds itself would never end.
pub const ADMITTED_RUN: &str = "SHOAL_ADMITTED_RUN";
/// The directory name of the worktree of the space, set only for a space
/// with one.
pub const WORKSPACE_NAME: &str = "SHOAL_WORKSPACE";
/// Colon-separated names of the port variables exported to the command.
pub const RESERVED_PORT_ENV: &str = "SHOAL_RESERVED_PORT_ENV";
/// Prefix of the default environment variable for a named port reservation.
pub const PORT_PREFIX: &str = "SHOAL_PORT_";
/// Colon-separated names of the secret variables an agent launch exported,
/// which hooks started beneath it drop.
pub const SECRET_ENV: &str = "SHOAL_SECRET_ENV";
/// Secret tool launcher directories an agent launch put on PATH, which hooks
/// started beneath it remove.
pub const SECRET_TOOLS: &str = "SHOAL_SECRET_TOOLS";
/// A rendered `[env]` entry that names directories to put first on the PATH
/// of the process it reaches instead of a variable to set; only presets
/// set it.
pub const PATH_PREFIX: &str = "SHOAL_PATH_PREFIX";
/// Which hook is running, using the configuration key without `_cmd`.
pub const HOOK: &str = "SHOAL_HOOK";
/// Set on an agent hook that waits in the background for the agent's next
/// update, outside the agent's process group, without doing work.
pub const WAITING_HOOK: &str = "SHOAL_WAITING_HOOK";
/// Recorded worktree path, including after removal, set only for a space
/// with a worktree.
pub const WORKSPACE_PATH: &str = "SHOAL_WORKSPACE_PATH";
/// JSON resource lease passed to permit hooks.
pub const RESOURCE_LEASE: &str = "SHOAL_RESOURCE_LEASE";
/// Requested completion policy passed to post-done hooks: `keep` or `cleanup`.
pub const DONE_CHOICE: &str = "SHOAL_DONE_CHOICE";
/// JSON array of the ready-for-review marks passed to post-ready hooks.
pub const REVIEW_MARKS: &str = "SHOAL_REVIEW_MARKS";
/// Marks a one-shot agent run, such as a review, and the processes it starts
/// with the run's directory, so the daemon stops only them after it was
/// killed.
pub const ONESHOT_RUN: &str = "SHOAL_ONESHOT_RUN";
/// Shortcut or configured agent name passed to agent-exit hooks.
pub const AGENT: &str = "SHOAL_AGENT";
/// Reported exit code, empty when the agent disconnected without reporting.
pub const AGENT_EXIT_CODE: &str = "SHOAL_AGENT_EXIT_CODE";
/// Whether the tracked execution finished without surviving processes.
pub const AGENT_EXIT_COMPLETE: &str = "SHOAL_AGENT_EXIT_COMPLETE";
/// File the shell wrapper reads to change directory after the command exits.
pub const SHELL_DIRECTIVE: &str = "SHOAL_SHELL_DIRECTIVE";
/// The terminal place, as JSON, that a start the daemon runs later for an
/// agent queue entry comes from.
pub const ORIGIN: &str = "SHOAL_ORIGIN";
/// The output format, `json` or `text`, of a command that selects neither
/// `--json` nor `--text`; Shoal sets `json` for the agents it launches.
pub const OUTPUT: &str = "SHOAL_OUTPUT";
/// `GIT_CONFIG_SYSTEM` as an agent's Git had it before its push gate named
/// the gate's file there: `=` and the value, or `-` where it was unset.
pub const UNGATED_GIT_CONFIG_SYSTEM: &str = "SHOAL_UNGATED_GIT_CONFIG_SYSTEM";
/// `GIT_CONFIG_NOSYSTEM` as an agent's Git had it before its push gate
/// removed it, as [`UNGATED_GIT_CONFIG_SYSTEM`] records its variable.
pub const UNGATED_GIT_CONFIG_NOSYSTEM: &str = "SHOAL_UNGATED_GIT_CONFIG_NOSYSTEM";
/// clap dynamic-completion trigger variable.
pub const COMPLETE: &str = "SHOAL_COMPLETE";
/// Set to `1` to print timing lines for profiling Shoal itself.
pub const PROFILE: &str = "SHOAL_PROFILE";
/// Set to `1` to let a debug build use the user's state directory and change
/// user-level files, for tests that run in a temporary home.
pub const DEV_USER_FILES: &str = "SHOAL_DEV_USER_FILES";
/// In a debug build, the URL of a scripted forge that the daemon sends every
/// forge request to instead, for tests.
pub const TEST_FORGE: &str = "SHOAL_TEST_FORGE";
/// In a debug build, the milliseconds a shell completion's lookup waits for
/// the daemon, for tests whose daemon may answer slowly.
pub const TEST_COMPLETION_LIMIT_MS: &str = "SHOAL_TEST_COMPLETION_LIMIT_MS";
/// Claude Code's configuration directory override (its `.claude.json` and skills).
pub const CLAUDE_CONFIG_DIR: &str = "CLAUDE_CONFIG_DIR";
/// Codex's user configuration and state directory override.
pub const CODEX_HOME: &str = "CODEX_HOME";
/// Variables that say where agents keep their configuration, which Shoal
/// keeps as an agent ran with them when it trusts the agent's directory, for
/// the repository's removal or move to clean the trust entries.
pub const AGENT_CONFIG_VARIABLES: [&str; 2] = [CLAUDE_CONFIG_DIR, CODEX_HOME];

/// Validate names configured in `[env]` before they reach a process.
pub fn validate_configured_environment(values: &BTreeMap<String, String>) -> Result<()> {
    for (name, value) in values {
        validate_configured_name("[env]", name)?;
        ensure!(!value.contains('\0'), "[env] value for {name} contains NUL");
    }
    Ok(())
}

/// A variable name `table` may set: portable, and outside Shoal's own names.
pub fn validate_configured_name(table: &str, name: &str) -> Result<()> {
    ensure!(
        name.bytes()
            .next()
            .is_some_and(|byte| byte.is_ascii_alphabetic() || byte == b'_')
            && name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_'),
        "invalid {table} variable name: {name}"
    );
    ensure!(
        !name.starts_with(PREFIX),
        "{table} variable conflicts with Shoal's execution environment: {name}"
    );
    Ok(())
}

/// The [`AGENT_CONFIG_VARIABLES`] of `inherited`, this process's
/// environment.
pub fn agent_config_environment(inherited: &Environment) -> BTreeMap<String, OsString> {
    AGENT_CONFIG_VARIABLES
        .into_iter()
        .filter_map(|name| Some((name.to_owned(), inherited.var_os(name)?.to_owned())))
        .collect()
}

/// The configured Claude Code directory, if any, of a process whose
/// variables `variable` reads; a relative override is an error.
pub fn claude_config_dir_from(
    variable: impl Fn(&str) -> Option<OsString>,
) -> Result<Option<PathBuf>> {
    absolute_dir(CLAUDE_CONFIG_DIR, variable(CLAUDE_CONFIG_DIR))
}

/// The configured Codex directory, if any, of a process whose variables
/// `variable` reads; a relative override is an error.
pub fn codex_home_from(variable: impl Fn(&str) -> Option<OsString>) -> Result<Option<PathBuf>> {
    absolute_dir(CODEX_HOME, variable(CODEX_HOME))
}

/// Variable `name` as `configured` sets it for a launch, else as
/// `inherited`, this process's environment, has it.
pub fn configured_var(
    configured: &BTreeMap<String, OsString>,
    name: &str,
    inherited: &Environment,
) -> Option<OsString> {
    (configured.get(name).cloned()).or_else(|| inherited.var_os(name).map(ToOwned::to_owned))
}

fn absolute_dir(name: &str, value: Option<OsString>) -> Result<Option<PathBuf>> {
    let Some(dir) = value else {
        return Ok(None);
    };
    let dir = PathBuf::from(dir);
    ensure!(dir.is_absolute(), "{name} must be an absolute path");
    Ok(Some(dir))
}

/// Rendered `[env]` values as a shell or another program sets them, with a
/// preset's directories first on the configured PATH, or else `inherited`.
pub fn export_configured(
    mut values: BTreeMap<String, String>,
    inherited: Option<OsString>,
) -> Result<BTreeMap<String, String>> {
    if let Some(prefix) = values.remove(PATH_PREFIX) {
        let path = values
            .get("PATH")
            .map(OsString::from)
            .or(inherited)
            .unwrap_or_default();
        let joined = joined_path(OsStr::new(&prefix), &path)
            .ok()
            .and_then(|joined| joined.into_string().ok());
        let joined = joined.context("PATH cannot be exported with the preset directories")?;
        values.insert("PATH".into(), joined);
    }
    Ok(values)
}

/// `directories` followed by `path`'s, without empty entries.
pub fn joined_path(
    directories: &OsStr,
    path: &OsStr,
) -> Result<OsString, std::env::JoinPathsError> {
    std::env::join_paths(
        std::env::split_paths(directories)
            .chain(std::env::split_paths(path))
            .filter(|entry| !entry.as_os_str().is_empty()),
    )
}

/// The directory for temporary files, which Shoal sets to the workspace's
/// or chat's own.
pub const TMPDIR: &str = "TMPDIR";

/// Variables a reserved port may never shadow when exported to a command.
pub const PROTECTED: [&str; 4] = ["HOME", "PATH", "SHELL", TMPDIR];

#[cfg(test)]
mod tests;
