use std::{
    collections::BTreeMap,
    ffi::OsString,
    path::PathBuf,
    sync::{Arc, OnceLock},
};

use clap::{Command, FromArgMatches};

use super::{candidates::LookupLimit, decorate::Target, settings::Settings};
use crate::cli::args::lease_paths::LeaseArg;
use crate::cli::args::sessions::RestoreTarget;
use crate::cli::args::space_arg::SpaceArg;
use crate::cli::args::workspace::WorktreeOrSpace;
use crate::paths::PathsExt;
use crate::{
    agent::Agent, cli::ui::Acting, client::connection::CommandPaths, env, paths::Paths,
    scoping::Scoping,
};
use shoal_protocol::launches::StartTarget;
use shoal_protocol::progress::StepNumber;
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::threads::ThreadNumber;

#[derive(Default)]
pub(super) struct Typed {
    pub(super) env: env::Environment,
    pub(super) limit: LookupLimit,
    pub(super) directory: Option<PathBuf>,
    /// The state directory `--state-dir` names, else the environment.
    pub(super) state: Option<PathBuf>,
    pub(super) workspace: Option<SpaceSelector>,
    /// Whether an issue, PR or set names the space the command acts on or
    /// takes files from, which only the daemon resolves.
    pub(super) daemon_resolves_target: bool,
    pub(super) label_target: Option<shoal_protocol::labels::EditTarget>,
    /// Whether the command converts a space, which for a scoped caller
    /// is its own before the directory's.
    pub(super) converting: bool,
    /// Whether the command acts on a trigger, in the caller's own chat
    /// before the directory's space.
    pub(super) triggering: bool,
    /// The workspace `--copy` names, whose checkpoints `--checkpoint` takes.
    pub(super) copy: Option<SpaceSelector>,
    /// The space `--parent` names, whose repository a child goes in.
    pub(super) parent: Option<SpaceSelector>,
    pub(super) in_workspace: Option<SpaceSelector>,
    /// The space `files add --from` takes files from, whose files
    /// `--id` names.
    pub(super) from: Option<SpaceSelector>,
    /// The pool of the lease path typed, whose members and leases complete.
    pub(super) pool: Option<String>,
    /// The step `--step` names, whose blockers complete.
    pub(super) step: Option<StepNumber>,
    /// The repository the command names, by `--repo` or as `start`'s first
    /// argument: config completion reads its config
    /// instead of the workspace's, and `--issue` takes its issues.
    pub(super) repository: Option<String>,
    pub(super) all: bool,
    pub(super) restore: RestoreAction,
    /// Workspaces already named on the line, which are not offered again.
    pub(super) named: Vec<String>,
    /// What the typed command sends for the space it acts on. The daemon judges
    /// the offered spaces by it.
    pub(super) acting: Option<Acting>,
    /// The agent `--agent` names, whose tool's efforts complete.
    pub(super) agent: Option<String>,
    /// The thread `send` posts in, its first word, whose surface
    /// `--action` answers.
    pub(super) thread: Option<ThreadNumber>,
    /// The choices `send --choice` offers, which `--recommend` names.
    pub(super) choices: Vec<String>,
    /// The registered repository `cleanup --repo` names, whose kept
    /// branches complete.
    pub(super) cleanup_repository: Option<String>,
    /// How many values of each argument that takes them in pairs, such as
    /// `config set`'s `KEY VALUE`, precede the word being completed.
    pub(super) paired_before: BTreeMap<&'static str, usize>,
    pub(super) settings: OnceLock<Settings>,
}

#[derive(Clone, Copy, Default)]
pub(super) enum RestoreAction {
    /// Removed spaces, which it reopens.
    #[default]
    Reopen,
    /// An existing workspace, for `--checkpoint`.
    Checkpoint,
    /// Spaces whose agent can resume, for `--discard-agent`.
    Discard,
}

impl RestoreAction {
    pub(super) fn of(matches: &clap::ArgMatches) -> Self {
        let given = |id: &str| matches.try_contains_id(id).unwrap_or(false);
        let discard = matches.try_get_one::<bool>("discard_agent").ok().flatten() == Some(&true);
        match (given("checkpoint"), discard) {
            (true, _) => Self::Checkpoint,
            (false, true) => Self::Discard,
            (false, false) => Self::Reopen,
        }
    }

    pub(super) fn target(self) -> Target {
        match self {
            Self::Reopen => Target::RemovedSpaces,
            Self::Checkpoint => Target::Workspaces,
            Self::Discard => Target::ResumeSpaces,
        }
    }
}

impl Typed {
    /// What `words`, the line up to and including the word being completed,
    /// say to `command`, in a process that inherited `env`.
    pub(super) fn of(command: &Command, words: &[OsString], env: env::Environment) -> Arc<Self> {
        let limit = env.var(env::TEST_COMPLETION_LIMIT_MS);
        let mut typed = Self {
            limit: LookupLimit::of(limit, cfg!(debug_assertions)),
            env,
            directory: std::env::current_dir().ok(),
            ..Self::default()
        };
        if !words.is_empty()
            && let Ok(matches) = command
                .clone()
                .ignore_errors(true)
                .try_get_matches_from(words)
        {
            typed.state = matches
                .try_get_one::<PathBuf>("state_dir")
                .ok()
                .flatten()
                .cloned();
            let mut leaf = &matches;
            let mut path = Vec::new();
            let mut ancestors = Vec::new();
            while let Some((name, child)) = leaf.subcommand() {
                path.push(name);
                ancestors.push(leaf);
                leaf = child;
            }
            typed.workspace = space_value(leaf, "workspace").or_else(|| space_value(leaf, "space"));
            let named = match space_args(leaf, "workspace") {
                given if given.is_empty() => space_args(leaf, "space"),
                given => given,
            };
            typed.named = named.into_iter().map(ToString::to_string).collect();
            if let Ok(Some(target)) =
                leaf.try_get_one::<crate::cli::args::space::SetTarget>("space")
            {
                use crate::cli::args::space::SetTarget;
                match target {
                    SetTarget::Space(space) => typed.workspace = space.selector().cloned(),
                    SetTarget::Entity(entity) => typed.label_target = Some(entity.clone()),
                }
            }
            // With only a tool to convert to, the first position is the space.
            if let Ok(Some(crate::cli::args::create::ConvertTarget::Space(space))) =
                leaf.try_get_one("mode")
            {
                typed.workspace = space.selector().cloned();
            }
            typed.converting = path.first() == Some(&"convert");
            typed.triggering = path.first() == Some(&"trigger");
            typed.daemon_resolves_target =
                names_resolved_space(leaf) || ancestors.iter().any(|m| names_item_globally(m));
            let selector = |id| (leaf.try_get_one::<SpaceSelector>(id).ok().flatten()).cloned();
            typed.copy = selector("copy");
            typed.parent = selector("parent");
            typed.in_workspace = selector("in_workspace");
            typed.from = space_value(leaf, "from");
            typed.pool = (leaf.try_get_one::<LeaseArg>("lease").ok().flatten())
                .and_then(LeaseArg::pool)
                .map(str::to_owned);
            typed.step = (leaf.try_get_one::<StepNumber>("step").ok().flatten()).copied();
            typed.repository = named_repository(leaf);
            typed.agent = (leaf.try_get_one::<Agent>("agent").ok().flatten())
                .map(|agent| agent.name().to_owned());
            typed.thread = (leaf.try_get_many::<String>("args").ok().flatten())
                .and_then(|mut words| words.next()?.parse().ok());
            typed.choices = (leaf.try_get_many::<String>("choices").ok().flatten())
                .map(|choices| choices.cloned().collect())
                .unwrap_or_default();
            if path.first() == Some(&"cleanup") {
                typed.cleanup_repository = value(leaf, "repo");
            }
            // The word being completed is the last value of its argument.
            for id in PAIRED {
                let values = leaf.try_get_many::<String>(id).ok().flatten();
                let before = values.map_or(0, |words| words.count().saturating_sub(1));
                typed.paired_before.insert(id, before);
            }
            typed.all = leaf.try_get_one::<bool>("all").ok().flatten() == Some(&true);
            if path == ["restore"] {
                typed.restore = RestoreAction::of(leaf);
            }
            typed.acting = typed_acting(words);
        }
        typed.state =
            (typed.state.take()).or_else(|| typed.env.var_os(env::STATE_DIR).map(PathBuf::from));
        Arc::new(typed)
    }
}

/// The arguments that take their values in pairs: `config set`'s
/// `KEY VALUE`, `pr review`'s `PATH:LINE BODY` and `send`'s `THREAD TEXT`.
const PAIRED: [&str; 4] = ["assignments", "lines", "old_lines", "args"];

impl Typed {
    pub(super) fn completes_second_of_pair(&self, id: &str) -> bool {
        (self.paired_before.get(id)).is_some_and(|before| !before.is_multiple_of(2))
    }

    pub(super) fn paths(&self) -> anyhow::Result<CommandPaths> {
        let paths = Paths::of_command(&self.env, self.state.clone())?;
        Ok(CommandPaths::new(paths, env::inherited_scope(&self.env)))
    }

    pub(super) fn workspace_scoping(&self) -> Scoping {
        Scoping::of_workspace(&self.env, env::inherited_scope(&self.env).is_some())
    }
}

/// The words of the line up to and including the one being completed. Bash,
/// zsh and elvish pass the words after the cursor too, with the index of the
/// current one in clap's variable; fish passes only those before it.
pub(super) fn up_to_cursor(mut words: Vec<OsString>, env: &env::Environment) -> Vec<OsString> {
    let index = env
        .var(CURRENT_WORD)
        .and_then(|index| index.parse::<usize>().ok());
    if let Some(index) = index {
        words.truncate(index + 1);
    }
    words
}

/// The variable in which clap's shell scripts pass the current word's index.
const CURRENT_WORD: &str = "_CLAP_COMPLETE_INDEX";

/// What the command in `words` sends for the space it acts on. None while
/// the words do not parse yet, such as while a required argument is missing.
pub(super) fn typed_acting(words: &[OsString]) -> Option<Acting> {
    let typed = &words[..words.len().saturating_sub(1)];
    let command = <crate::cli::Cli as clap::CommandFactory>::command().ignore_errors(true);
    let matches = command.try_get_matches_from(typed).ok()?;
    let cli = crate::cli::Cli::from_arg_matches(&matches).ok()?;
    cli.command.as_ref().and_then(crate::cli::commands::acting)
}

/// The repository `matches` names: `--repo`, else a repository argument,
/// which for `start` is a target that names it, as a
/// repository's name or URL or an item's link does.
fn named_repository(matches: &clap::ArgMatches) -> Option<String> {
    let start_target = || {
        let target = matches
            .try_get_one::<StartTarget>("repository")
            .ok()
            .flatten()?;
        // A number names an issue, unless the start names its branch or
        // issue another way, as the launch decides it.
        let given = |id: &str| matches.try_contains_id(id).unwrap_or(false);
        let names_branch = ["branch", "issue", "pr", "ci"].into_iter().any(given);
        match target.clone().decided(names_branch).ok()? {
            StartTarget::Repository(name) => Some(name),
            linked => linked
                .linked_repository()
                .map(|forge| forge.repository_url()),
        }
    };
    (value(matches, "repository_override"))
        .or_else(|| value(matches, "repo"))
        .or_else(|| value(matches, "repository"))
        .or_else(start_target)
}

fn value(matches: &clap::ArgMatches, id: &str) -> Option<String> {
    matches.try_get_one::<String>(id).ok().flatten().cloned()
}

/// Whether `matches` name their space, or the one `--from` takes files
/// from, by an issue, PR or set: in the space argument or `--from`, or
/// with `--pr` or `--issue` in its place.
fn names_resolved_space(matches: &clap::ArgMatches) -> bool {
    let item = |id: &str| {
        let value = space_args(matches, id).into_iter().next();
        matches!(value, Some(SpaceArg::Item(_) | SpaceArg::Set(_)))
    };
    item("space")
        || item("workspace")
        || item("from")
        || matches.try_contains_id("ItemSpace").unwrap_or(false)
}

/// Whether a command group's `--pr` or `--issue`, which its subcommands
/// take as global flags, names the space: a group's matches hold only its
/// own arguments, so a subcommand's own `--issue` never shows there.
fn names_item_globally(matches: &clap::ArgMatches) -> bool {
    let given = |id: &str| matches.try_contains_id(id).unwrap_or(false);
    given("pr") || given("issue")
}

/// The space the argument `id` selects by its own selector; an issue or PR
/// selects none without asking the daemon.
fn space_value(matches: &clap::ArgMatches, id: &str) -> Option<SpaceSelector> {
    let value = space_args(matches, id).into_iter().next();
    value.and_then(SpaceArg::selector).cloned()
}

/// The spaces the argument `id` names, also where it takes removed
/// worktrees beside them, as `shoal restore` does.
fn space_args<'a>(matches: &'a clap::ArgMatches, id: &str) -> Vec<&'a SpaceArg> {
    if let Some(spaces) = matches.try_get_many::<SpaceArg>(id).ok().flatten() {
        return spaces.collect();
    }
    if let Some(target) = matches.try_get_one::<WorktreeOrSpace>(id).ok().flatten() {
        return match target {
            WorktreeOrSpace::Space(space) => vec![space],
            WorktreeOrSpace::Worktree(_) => Vec::new(),
        };
    }
    let targets = matches.try_get_many::<RestoreTarget>(id).ok().flatten();
    (targets.into_iter().flatten())
        .filter_map(|target| match target {
            RestoreTarget::Space(space) => Some(space),
            RestoreTarget::Worktree(_) => None,
        })
        .collect()
}
