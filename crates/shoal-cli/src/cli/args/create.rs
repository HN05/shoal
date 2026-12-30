use std::{ffi::OsString, path::PathBuf};

use clap::{Args, Subcommand};

use crate::cli::args::space_arg::SpaceArg;
use crate::{
    agent::Agent,
    cli::args::{
        AgentParser, ModelArgs, issue_input, permission_assignment, pull_input, run_input,
    },
    config::{modes::ModeName, permissions::PermissionChange},
};
use shoal_ids::checkpoint_numbers::CheckpointNumber;
use shoal_protocol::hub::MachineSelector;
use shoal_protocol::launches::{ItemChoice, Launch, SpaceChoice, StartTarget};
use shoal_protocol::links::issue::Claim;
use shoal_protocol::model::WorktreeSelector;
use shoal_protocol::space_names::SpaceSelector;

fn start_target(input: &str) -> Result<StartTarget, String> {
    input.parse().map_err(|error| format!("{error:#}"))
}

#[derive(Debug, Subcommand)]
#[command(defer = true)]
pub enum CreateCommand {
    /// Start an agent in a new or existing workspace or chat.
    ///
    /// The mode decides what the agent is told and the kind of space it
    /// starts in; with --in, whether it is the workspace's worker or a chat
    /// in its worktree. Run inside a space, a new space goes below it.
    Start(Box<StartArgs>),
    /// Create a workspace in someone else's repository for a PR.
    ///
    /// Shoal clones the repository and, when you cannot push to it, forks it
    /// and pushes your branches to the fork. Once nothing of it is left, it
    /// removes the clone.
    Contribute(ContributeArgs),
    /// Change a space's mode or its agent tool.
    ///
    /// The agent restarts in the mode from a fork of its session, told the
    /// mode's instructions, or another tool takes the work over from copies
    /// of its sessions. A running agent changes once its turn ends, a
    /// stopped or asleep one at once. The space stays the same: it keeps
    /// its worktree, or goes on without one, and its number, name, parent,
    /// children, links, threads, files and progress. A space's agent
    /// converts its own space and those below it, and raises no permission
    /// above its own.
    Convert(ConvertArgs),
}

/// What `convert` takes first: a mode, or with `--agent` alone, the space.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConvertTarget {
    Mode(ModeName),
    Space(SpaceArg),
}

impl std::str::FromStr for ConvertTarget {
    type Err = std::convert::Infallible;

    fn from_str(word: &str) -> Result<Self, Self::Err> {
        Ok(match SpaceArg::parse(word) {
            Ok(space) => Self::Space(space),
            Err(_) => Self::Mode(word.into()),
        })
    }
}

#[derive(Debug, Args)]
pub struct ConvertArgs {
    /// The mode the agent restarts in; without one, --agent keeps the
    /// space's.
    #[arg(required_unless_present = "agent")]
    pub mode: Option<ConvertTarget>,
    /// The space, by number, ID or issue or PR URL; defaults to the space this runs in,
    /// else a picker.
    pub space: Option<SpaceArg>,
    /// Hand the space's work to another agent tool, a built-in agent or a
    /// configured command. It starts a new session, told where copies of
    /// the space's sessions so far are, which go into its attached files.
    #[arg(short = 'a', long, value_parser = AgentParser)]
    pub agent: Option<Agent>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
    #[command(flatten)]
    pub carrying: CarryingArgs,
}

impl ConvertArgs {
    /// The mode and the space the two positions name, which `convert SPACE
    /// --agent TOOL` leaves without a mode.
    pub fn named(&self) -> anyhow::Result<(Option<ModeName>, Option<SpaceArg>)> {
        match (&self.mode, &self.space) {
            (Some(ConvertTarget::Space(space)), Some(second)) => {
                anyhow::bail!("pass one space, not both {space} and {second}")
            }
            (Some(ConvertTarget::Space(space)), None) if self.agent.is_none() => {
                anyhow::bail!("name the mode to convert {space} to, or an agent tool with --agent")
            }
            (Some(ConvertTarget::Space(space)), None) => Ok((None, Some(space.clone()))),
            (Some(ConvertTarget::Mode(mode)), space) => Ok((Some(mode.clone()), space.clone())),
            (None, space) => Ok((None, space.clone())),
        }
    }

    pub fn change(&self) -> crate::protocol::AgentChange {
        self.carrying.clone().change(self.agent.clone())
    }
}

#[derive(Debug, Default, Clone, Args)]
pub struct CarryingArgs {
    #[command(flatten)]
    pub model: ModelArgs,
    /// Set a permission of the agent, as KEY=VALUE such as push=propose;
    /// KEY=mode drops the value given before, and keys left out keep
    /// theirs. Repeatable. A space's agent gives only what it holds itself.
    #[arg(long = "permission", value_name = "KEY=VALUE", value_parser = permission_assignment)]
    pub permissions: Vec<PermissionChange>,
    /// What the agent is told after its mode's instructions.
    #[arg(last = true)]
    pub note: Vec<String>,
}

impl CarryingArgs {
    pub fn change(self, agent: Option<Agent>) -> crate::protocol::AgentChange {
        crate::protocol::AgentChange {
            agent,
            model: self.model.into(),
            permissions: PermissionChange::combined(&self.permissions),
            note: (!self.note.is_empty()).then(|| self.note.join(" ")),
        }
    }
}

#[derive(Debug, Default, Clone, Args)]
pub struct StartArgs {
    /// The mode the agent starts in; for an issue or PR carrying a mode's
    /// [modes.NAME] label, that mode; else on a terminal, a picker; else
    /// worker.
    #[arg(short = 'm', long)]
    pub mode: Option<crate::config::modes::ModeName>,
    /// Set a permission of the agent, as KEY=VALUE such as push=propose or
    /// merge=direct, whatever its mode or the space above allows;
    /// repeatable. A space's agent gives only what it holds itself.
    #[arg(long = "permission", value_name = "KEY=VALUE", value_parser = permission_assignment)]
    pub permissions: Vec<crate::config::permissions::PermissionChange>,
    /// The new space's priority: low, normal (the default), urgent, or a
    /// number from 0 to 100; its queued work starts before lower ones'. A
    /// space's agent gives at most its own space's.
    #[arg(long)]
    pub priority: Option<shoal_protocol::priority::Priority>,
    /// Start the own agent of this ready workspace instead of a new space,
    /// in a mode that opens a worktree; without a value, the current
    /// workspace, else a picker.
    #[arg(
        long = "in",
        num_args = 0..=1,
        value_name = "WORKSPACE",
        conflicts_with_all = ["branch", "path", "base", "git_profile", "skip_setup", "copy", "checkpoint"]
    )]
    pub in_workspace: Option<Option<SpaceSelector>>,
    /// A worktree the new space reads, as w12, or a space by number or ID
    /// whose worktree it reads: its agent tool gets it as a readable
    /// directory. Repeatable.
    #[arg(long = "read", value_name = "WORKTREE|SPACE")]
    pub reads: Vec<ReadTarget>,
    /// An existing worktree, as w12, that the new space writes and its agent
    /// works in, in place of a new one.
    #[arg(
        long,
        value_name = "WORKTREE",
        conflicts_with_all = [
            "in_workspace", "replace", "branch", "pr", "ci", "path", "base", "git_profile",
            "skip_setup", "disposable", "copy", "checkpoint", "repository_override"
        ]
    )]
    pub write: Option<WorktreeSelector>,
    /// Discard the stopped or asleep agent of the workspace the start goes
    /// into, with --in or by its branch or issue, and start the new agent in
    /// its place; a running agent stays.
    #[arg(long)]
    pub replace: bool,
    /// The space the new one goes below, by number or ID, 0 for the top
    /// level; defaults to the space this runs in, else space 0.
    #[arg(long, value_name = "SPACE")]
    pub parent: Option<SpaceSelector>,
    /// The joined machine the new space starts on, by the number or name
    /// shoal network ls shows, or its ID, where that machine's queue starts its agent in
    /// the background, or at once for --here and --focus, which attach this
    /// terminal to it there. Without a value, or naming this machine, it keeps
    /// the start here; without the flag, the hub's placement picks the machine.
    #[arg(
        long,
        value_name = "MACHINE",
        num_args = 0..=1,
        default_missing_value = "",
        conflicts_with = "in_workspace"
    )]
    pub machine: Option<MachineSelector>,
    /// Run in this terminal instead of a new tab or detached session.
    #[arg(short = 'H', long)]
    pub here: bool,
    /// Give the new tab or session the terminal, overriding the `focus` setting;
    /// its agent starts now, as with --now.
    #[arg(short = 'f', long, conflicts_with = "here")]
    pub focus: bool,
    /// Return only once a new workspace is set up, with its worktree, setup
    /// and post-setup hook done, instead of once it is recorded.
    #[arg(long)]
    pub wait: bool,
    /// Registered repository, or an issue, PR, CI run or branch URL;
    /// defaults to the current checkout or workspace, else a picker.
    #[arg(value_parser = start_target)]
    pub repository: Option<StartTarget>,
    /// Repository for an issue number or a pasted link.
    #[arg(short = 'r', long = "repo")]
    pub repository_override: Option<String>,
    /// The branch to start on, as git switch takes it: an existing local
    /// branch or remote/branch opens, in its workspace when one has it, as
    /// --in does; any other name is a new branch, never suffixed. A
    /// portable workspace name is derived from it.
    #[arg(long, value_name = "NAME")]
    pub branch: Option<String>,
    /// The forge issue number or URL the agent starts on; a workspace's name
    /// derives from it. Without a value, offers the open issues, those
    /// carrying the label of the mode --mode names where it has one.
    #[arg(short = 'i', long, num_args = 0..=1, value_parser = issue_input)]
    pub issue: Option<Option<crate::forge::items::reference::ItemInput>>,
    /// The forge PR number or URL whose branch a new workspace starts on, as
    /// a PR link does. Without a value, offers the open PRs, those carrying
    /// the label of the mode --mode names where it has one.
    #[arg(long, num_args = 0..=1, value_parser = pull_input)]
    pub pr: Option<Option<super::ItemArg>>,
    /// The CI run the agent starts on, by the number in its URL or the URL,
    /// as a run link does: in its PR's or branch's workspace, or a chat for a
    /// run on the default branch or a tag. Without a value, offers the runs
    /// that fail now.
    #[arg(long, num_args = 0..=1, value_parser = run_input)]
    pub ci: Option<Option<crate::forge::items::reference::ItemInput>>,
    /// Create this worktree at an exact new directory instead of the repository default.
    #[arg(long)]
    pub path: Option<PathBuf>,
    /// Starting Git ref of a new branch, or a space by number or ID whose
    /// branch it starts from once the worktree is created (defaults to the
    /// repository's default branch, refreshed from its upstream; a remote
    /// branch such as origin/feature is fetched first); for an existing
    /// branch, the ref its changes are compared against.
    #[arg(long, value_name = "REF|SPACE")]
    pub base: Option<String>,
    /// Apply a named Git profile to the new worktree, overriding repository defaults.
    #[arg(long)]
    pub git_profile: Option<String>,
    /// Start a built-in agent or a named profile. Defaults to the best
    /// available profile of the agent tiers, otherwise a picker.
    #[arg(short = 'a', long, value_parser = AgentParser)]
    pub agent: Option<Agent>,
    #[command(flatten)]
    pub agent_settings: crate::cli::args::AgentSettingsArgs,
    /// Start the agent from a fork of the session of the parent space's
    /// agent, or with --copy of the copied workspace's, so it begins with
    /// that conversation, which stays unchanged.
    #[arg(long, conflicts_with = "checkpoint")]
    pub fork: bool,
    /// Start the agent now even when max_heavy_agents is reached, instead of
    /// queuing it. A new workspace does not wait for a seed build.
    #[arg(long)]
    pub now: bool,
    /// Queue the agent until this work is complete: a space, such as s12,
    /// an issue, PR or CI run, such as i42, or a queued agent by its ID;
    /// repeat for more. An issue's agent is also blocked by the issues the
    /// forge records as blocking it.
    #[arg(long, value_name = "BLOCKER", conflicts_with_all = ["now", "focus"])]
    pub add_blocker: Vec<String>,
    /// Assign the issue even while another space works it.
    #[arg(short = 'y', long)]
    pub yes: bool,
    /// The new space's name, free text at most 40 columns wide; defaults
    /// to the linked issue's or PR's title, else a workspace's branch, or
    /// for a chat "<repo> <mode>", or "<workspace name> chat" with --in.
    #[arg(long)]
    pub name: Option<shoal_protocol::space_names::SpaceName>,
    #[command(flatten)]
    pub copy: CopyArgs,
    #[command(flatten)]
    pub creation: CreationArgs,
    #[command(flatten)]
    pub model: ModelArgs,
    /// Give the agent a task after any named issue, PR or CI run and before
    /// the mode's instructions. Use - to read the task from standard input.
    #[arg(long, value_name = "TEXT")]
    pub prompt: Option<String>,
    /// Pass arguments to the agent. With --prompt, Shoal forwards them unchanged.
    #[arg(last = true)]
    pub args: Vec<OsString>,
}

/// What `--read` names: a worktree, as w12, or a space for its worktree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadTarget {
    Worktree(WorktreeSelector),
    Space(SpaceSelector),
}

impl std::str::FromStr for ReadTarget {
    type Err = anyhow::Error;

    fn from_str(text: &str) -> anyhow::Result<Self> {
        match crate::cli::args::worktree_number(text) {
            Some(number) => Ok(Self::Worktree(WorktreeSelector::Number(number?))),
            None => SpaceSelector::parse(text).map(Self::Space),
        }
    }
}

impl StartArgs {
    /// The launch these ask for, apart from the agent's task, the session
    /// `--fork` forks and where the start is made, which only this process
    /// reads.
    pub(in crate::cli) fn launch(&self, pr: Option<ItemChoice>) -> Launch {
        Launch {
            target: self.repository.clone(),
            repository: self.repository_override.clone(),
            branch: self.branch.clone(),
            path: self.path.clone(),
            base: self.base.clone(),
            git_profile: self.git_profile.clone(),
            issue: self.issue.clone().map(ItemChoice::from),
            pr,
            ci: self.ci.clone().map(ItemChoice::from),
            copy: self.copy.copy.clone().map(SpaceChoice::from),
            checkpoint: self.copy.checkpoint,
            skip_setup: self.creation.skip_setup,
            labels: self.creation.label.iter().cloned().collect(),
            disposable: self.creation.disposable,
            in_workspace: self.in_workspace.clone().map(SpaceChoice::from),
            reads: (self.reads.iter())
                .filter_map(|read| match read {
                    ReadTarget::Space(space) => Some(space.clone()),
                    ReadTarget::Worktree(_) => None,
                })
                .collect(),
            read_worktrees: (self.reads.iter())
                .filter_map(|read| match read {
                    ReadTarget::Worktree(worktree) => Some(worktree.clone()),
                    ReadTarget::Space(_) => None,
                })
                .collect(),
            write: self.write.clone(),
            replace: self.replace,
            mode: self.mode.clone(),
            agent: self.agent.clone(),
            agent_settings: self.agent_settings.settings(),
            model: self.model.clone().into(),
            fork: None,
            fork_from: self.fork.then_some(SpaceChoice::Current),
            carried_copy: None,
            name: self.name.clone(),
            priority: self.priority,
            permissions: PermissionChange::combined(&self.permissions).set,
            parent: self.parent.clone(),
            blockers: self.add_blocker.clone(),
            claim: Claim::confirmed(self.yes),
            now: self.now,
            here: false,
            needs_this_machine: self.machine == Some(MachineSelector::This),
            task: Vec::new(),
            prompt: None,
            directory: None,
            env: None,
            setup_env: None,
            unplaceable: None,
            machine: self.machine.clone().and_then(MachineSelector::named),
            forwarded: None,
            pooled: None,
            item_labels: None,
        }
    }
}

#[derive(Debug, Default, Clone, Args)]
pub struct CopyArgs {
    /// Start from a copy of this workspace's current files, uncommitted and
    /// untracked ones included; without a value, the current workspace, else
    /// a picker. Conflicts with --base.
    #[arg(long, num_args = 0..=1, value_name = "WORKSPACE", conflicts_with = "base")]
    pub copy: Option<Option<SpaceSelector>>,
    /// Start from this checkpoint of the --copy workspace, live or removed,
    /// instead of its current files; shoal restore <workspace> --checkpoint
    /// lists them.
    #[arg(long, value_name = "NUMBER", conflicts_with = "base")]
    pub checkpoint: Option<CheckpointNumber>,
}

impl CopyArgs {
    pub fn is_set(&self) -> bool {
        self.copy.is_some() || self.checkpoint.is_some()
    }
}

#[derive(Debug, Default, Clone, Args)]
pub struct CreationArgs {
    /// Give the new space this label. Repeat for more labels.
    #[arg(long)]
    pub label: Vec<String>,
    /// Skip setup.command, hooks.pre_setup, setup.copy_ignored, hooks.post_setup
    /// and the removal hooks; `shoal setup` runs the setup later.
    #[arg(long)]
    pub skip_setup: bool,
    /// Nothing in it is worth keeping: every removal deletes it whatever it
    /// holds, without asking or keeping anything to restore, and deletes a
    /// workspace's branch.
    #[arg(long)]
    pub disposable: bool,
}

impl From<CreationArgs> for crate::protocol::CreationOptions {
    fn from(args: CreationArgs) -> Self {
        Self {
            name: None,
            skip_setup: args.skip_setup,
            labels: args.label.into_iter().collect(),
            disposable: args.disposable,
            priority: None,
        }
    }
}

#[derive(Debug, Args)]
pub struct ContributeArgs {
    /// Run in this terminal instead of a new tab or detached session.
    #[arg(short = 'H', long)]
    pub here: bool,
    /// Give the new tab or session the terminal, overriding the `focus` setting;
    /// its agent starts now, as with --now.
    #[arg(short = 'f', long, conflicts_with = "here")]
    pub focus: bool,
    /// Return only once a new workspace is set up, with its worktree, setup
    /// and post-setup hook done, instead of once it is recorded.
    #[arg(long)]
    pub wait: bool,
    /// Repository URL, or an issue, PR or branch URL.
    #[arg(value_parser = start_target)]
    pub target: StartTarget,
    /// The branch to start on, as git switch takes it: an existing local
    /// branch or remote/branch opens, in its workspace when one has it, as
    /// --in does; any other name is a new branch, never suffixed. A
    /// portable workspace name is derived from it.
    #[arg(long, value_name = "NAME")]
    pub branch: Option<String>,
    /// Start a built-in agent or a configured command after worktree creation.
    #[arg(short = 'a', long, value_parser = AgentParser)]
    pub agent: Option<Agent>,
    /// Start the agent now even when max_heavy_agents is reached, instead of
    /// queuing it. A new workspace does not wait for a seed build.
    #[arg(long)]
    pub now: bool,
    #[command(flatten)]
    pub model: ModelArgs,
    /// Arguments forwarded to the agent.
    #[arg(last = true)]
    pub args: Vec<OsString>,
}

#[cfg(test)]
mod tests;
