use std::{
    collections::BTreeMap,
    ffi::{OsStr, OsString},
};

use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, Serialize};
use shoal_refs::{BranchName, CommitId};

use crate::{
    model::{Workspace, WorktreeRef},
    placeholders::render_os as render,
};

pub type Commands = BTreeMap<String, Vec<String>>;

/// The `[commands]` entries, by name.
pub type CommandEntries = BTreeMap<String, CommandEntry>;

/// A `[commands]` entry: the argument array it runs, and whether higher-ranked
/// work or protection may pause its runs rather than stop them. An array alone
/// pauses; a table with `cmd` and `pause = false` never does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "EntryForm", into = "EntryForm")]
pub struct CommandEntry {
    pub argv: Vec<String>,
    pub pauses: bool,
}

impl CommandEntry {
    /// An entry that runs `argv` and pauses.
    pub fn new(argv: Vec<String>) -> Self {
        Self { argv, pauses: true }
    }
}

/// How the config file writes an entry.
#[derive(Serialize, Deserialize)]
#[serde(
    untagged,
    expecting = "an argument array, or a table with cmd and pause"
)]
enum EntryForm {
    Argv(Vec<String>),
    Table(EntryTable),
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct EntryTable {
    cmd: Vec<String>,
    #[serde(default = "pauses_by_default")]
    pause: bool,
}

fn pauses_by_default() -> bool {
    true
}

impl From<EntryForm> for CommandEntry {
    fn from(form: EntryForm) -> Self {
        match form {
            EntryForm::Argv(argv) => Self::new(argv),
            EntryForm::Table(EntryTable { cmd, pause }) => Self {
                argv: cmd,
                pauses: pause,
            },
        }
    }
}

impl From<CommandEntry> for EntryForm {
    fn from(entry: CommandEntry) -> Self {
        match entry.pauses {
            true => Self::Argv(entry.argv),
            false => Self::Table(EntryTable {
                cmd: entry.argv,
                pause: false,
            }),
        }
    }
}

/// The argument array of each of `entries`.
pub fn argvs(entries: &CommandEntries) -> Commands {
    (entries.iter())
        .map(|(name, entry)| (name.clone(), entry.argv.clone()))
        .collect()
}

pub(crate) fn validate(commands: &Commands) -> Result<()> {
    for (name, argv) in commands {
        crate::validate::lowercase_name("command", name)?;
        ensure!(
            argv.first()
                .is_some_and(|program| !program.trim().is_empty())
                && argv.iter().all(|arg| !arg.contains('\0')),
            "command {name:?} needs a nonempty executable and arguments without NUL bytes"
        );
        ensure!(
            argv[0] != "{args}" && argv.iter().filter(|arg| *arg == "{args}").count() <= 1,
            "command {name:?} may contain {{args}} once, after its executable"
        );
    }
    Ok(())
}

pub fn uses_diff_base(argv: &[String]) -> bool {
    argv.iter().any(|arg| arg.contains("{diff_base}"))
}

const WORKSPACE_ONLY: &[&str] = &["{workspace}", "{branch}", "{diff_base}"];

pub(crate) fn workspace_only_placeholder(argv: &[String]) -> Option<&'static str> {
    WORKSPACE_ONLY
        .iter()
        .copied()
        .find(|key| argv.iter().any(|arg| arg.contains(key)))
}

pub(crate) fn workspace_fields<'a>(
    workspace: &'a Workspace,
    diff_base: Option<&'a CommitId>,
) -> Vec<(&'static str, &'a OsStr)> {
    let mut fields = vec![
        ("{workspace}", OsStr::new(workspace.directory_name())),
        (
            "{branch}",
            OsStr::new(
                workspace
                    .branch()
                    .map(BranchName::as_str)
                    .unwrap_or_default(),
            ),
        ),
        ("{path}", workspace.path.as_os_str()),
    ];
    if let Some(base) = diff_base {
        fields.push(("{diff_base}", base.as_ref()));
    }
    fields
}

pub(crate) fn expand_with_fields(
    commands: &Commands,
    name: &str,
    workspace: &Workspace,
    args: Vec<OsString>,
    extra_fields: &[(&str, &OsStr)],
    diff_base: Option<&CommitId>,
) -> Result<Vec<OsString>> {
    let argv = commands
        .get(name)
        .with_context(|| format!("unknown command {name:?}"))?;
    let mut fields = workspace_fields(workspace, diff_base);
    fields.extend_from_slice(extra_fields);
    Ok(substitute(argv, &fields, args))
}

pub(crate) fn substitute_outside_workspace(
    name: &str,
    argv: &[String],
    fields: &[(&str, &OsStr)],
    args: Vec<OsString>,
) -> Result<Vec<OsString>> {
    if let Some(placeholder) = workspace_only_placeholder(argv) {
        anyhow::bail!(
            "the {name} command uses {placeholder}, which has no value outside a workspace"
        );
    }
    Ok(substitute(argv, fields, args))
}

/// `argv` of the command `name` for a worktree a space has access to,
/// whose directory name, branch and path fill `{workspace}`, `{branch}` and
/// `{path}`.
pub fn expand_in_worktree(
    name: &str,
    argv: &[String],
    worktree: &WorktreeRef,
    args: Vec<OsString>,
) -> Result<Vec<OsString>> {
    ensure!(
        !uses_diff_base(argv),
        "the {name} command uses {{diff_base}}, which only a space's own worktree has"
    );
    let branch = (worktree.branch.as_ref()).map_or("", BranchName::as_str);
    let fields = [
        ("{workspace}", worktree.path.file_name().unwrap_or_default()),
        ("{branch}", OsStr::new(branch)),
        ("{path}", worktree.path.as_os_str()),
    ];
    Ok(substitute(argv, &fields, args))
}

pub fn without_argument(commands: &Commands, name: &str, placeholder: &str) -> Commands {
    let mut commands = commands.clone();
    if let Some(argv) = commands.get_mut(name) {
        argv.retain(|arg| arg != placeholder);
    }
    commands
}

pub(crate) fn substitute(
    argv: &[String],
    fields: &[(&str, &OsStr)],
    args: Vec<OsString>,
) -> Vec<OsString> {
    let mut command = Vec::new();
    let mut args = Some(args);
    for arg in argv {
        if arg == "{args}" {
            command.extend(args.take().unwrap_or_default());
        } else {
            command.push(render(arg, fields));
        }
    }
    command.extend(args.unwrap_or_default());
    command
}

#[cfg(test)]
mod tests;
