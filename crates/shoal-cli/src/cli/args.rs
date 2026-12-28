pub mod approvals;
pub mod changes;
pub mod ci;
pub mod conversations;
pub mod coordination;
pub mod create;
pub mod diff_target;
mod forge;
pub mod integration;
pub mod internal;
pub mod items;
pub mod lease_paths;
pub mod lifecycle;
pub mod merge;
pub mod network;
pub mod repository;
pub mod resources;
pub mod run;
pub mod service;
pub mod sessions;
pub mod space;
pub mod space_arg;
pub mod threads;
pub mod transfer;
pub mod workspace;

use std::path::PathBuf;

use clap::Args;

use crate::agent::Agent;
pub(in crate::cli) use forge::{
    ItemArg, issue_arg, issue_input, item_input, pull_input, run_input,
};
use shoal_protocol::{hub::MachineSelector, space_names::SpaceSelector};
use space_arg::SpaceArg;

#[derive(Debug, Default, Args)]
pub struct ConfirmationArgs {
    /// Confirm without prompting.
    #[arg(short = 'y', long)]
    pub yes: bool,
}

// The page of a set a read shows. A doc comment here would become the
// description of each command that flattens it.
#[derive(Debug, Clone, PartialEq, Eq, Args)]
pub struct PageArgs {
    /// Limit the number of results, newest first.
    #[arg(long, value_name = "N", default_value_t = PageArgs::LIMIT)]
    pub limit: u32,
    /// Continue after the selector shown on the previous page.
    #[arg(long, value_name = "SELECTOR", value_parser = shoal_selectors::Selector::parse)]
    pub after: Option<shoal_selectors::Selector>,
}

impl Default for PageArgs {
    fn default() -> Self {
        Self {
            limit: Self::LIMIT,
            after: None,
        }
    }
}

impl PageArgs {
    pub const LIMIT: u32 = 20;

    pub fn page(&self) -> shoal_protocol::entities::Page {
        shoal_protocol::entities::Page {
            limit: Some(self.limit),
            after: self.after,
        }
    }
}

#[derive(Debug, Default)]
pub struct SpaceFilter {
    pub space: Option<SpaceSelector>,
    pub all: bool,
}

#[derive(Debug, Default)]
pub struct SpaceTargets {
    pub space: Vec<SpaceSelector>,
    pub all: bool,
    pub machines: Vec<MachineSelector>,
}

#[derive(Debug, Default, Args)]
pub struct SpaceTargetArgs {
    #[arg(value_name = "SPACE")]
    pub space: Vec<SpaceArg>,
    #[command(flatten)]
    pub by_item: space_arg::ItemSpace,
    /// All workspaces.
    #[arg(short = 'A', long, conflicts_with_all = ["space", "ItemSpace"])]
    pub all: bool,
    /// The spaces of this joined machine instead, as --all selects them here, by the number or
    /// name shoal network ls shows, or its ID; without a value, this machine. Repeatable.
    #[arg(
        long = "machine",
        value_name = "MACHINE",
        num_args = 0..=1,
        default_missing_value = "",
        conflicts_with_all = ["space", "ItemSpace", "all"]
    )]
    pub machines: Vec<MachineSelector>,
}

#[derive(Debug, Default, Args)]
pub struct BodyArgs {
    /// Text of the description or comment.
    #[arg(long)]
    pub body: Option<String>,
    /// Read the text from a file.
    #[arg(long, value_name = "PATH", conflicts_with = "body")]
    pub body_file: Option<PathBuf>,
}

#[derive(Debug, Default, Clone, clap::Args)]
pub struct ModelArgs {
    /// Override the profile and shared model for this launch.
    #[arg(long, value_parser = clap::builder::NonEmptyStringValueParser::new())]
    pub model: Option<String>,
    /// Override the profile and shared reasoning effort for this launch.
    #[arg(long, value_parser = clap::builder::NonEmptyStringValueParser::new())]
    pub effort: Option<String>,
}

impl From<ModelArgs> for crate::agent::ModelChoice {
    fn from(args: ModelArgs) -> Self {
        Self {
            model: args.model,
            effort: args.effort,
        }
    }
}

#[derive(Debug, Default, Clone, clap::Args)]
pub struct AgentSettingsArgs {
    /// Take the agent from these profiles, a comma-separated tier of equal
    /// profiles, over the mode's agents.ranking; repeat for each tier, best
    /// first.
    #[arg(long = "agent-tier", value_name = "PROFILES", value_parser = agent_tier)]
    pub agent_tiers: Vec<shoal_protocol::agent_tiers::AgentTier>,
    /// Let an agent whose profile runs out switch to any profile of its
    /// tiers, only those of its own harness, or off to wait.
    #[arg(long, value_name = "SWITCH")]
    pub agent_switch: Option<shoal_protocol::agent_tiers::ProfileSwitch>,
    /// Take a profile of this family only when no other of its tier is
    /// available; repeat for more families. A profile's family is its
    /// harness unless config sets one.
    #[arg(long = "agent-avoid", value_name = "FAMILY")]
    pub agent_avoid: Vec<shoal_protocol::agent_tiers::AgentFamily>,
}

impl AgentSettingsArgs {
    pub(in crate::cli) fn settings(&self) -> shoal_protocol::agent_tiers::SpaceAgentSettings {
        let tiers = (!self.agent_tiers.is_empty())
            .then(|| shoal_protocol::agent_tiers::AgentTiers::new(self.agent_tiers.clone()));
        shoal_protocol::agent_tiers::SpaceAgentSettings {
            tiers,
            switch: self.agent_switch,
            avoid: self.agent_avoid.iter().cloned().collect(),
        }
    }
}

/// Parse one `--agent-tier A,B`: profiles of equal standing.
fn agent_tier(text: &str) -> Result<shoal_protocol::agent_tiers::AgentTier, String> {
    let agents = (text.split(','))
        .map(|name| name.trim().parse::<crate::agent::Agent>())
        .collect::<anyhow::Result<Vec<_>>>()
        .map_err(|error| format!("{error:#}"))?;
    Ok(shoal_protocol::agent_tiers::AgentTier::new(agents))
}

/// Parse one `--permission KEY=VALUE`. `KEY=mode` drops the key's value.
/// The worktree number `text` names as `w12`; none for text in another
/// form, which another selector may take.
pub(in crate::cli) fn worktree_number(
    text: &str,
) -> Option<anyhow::Result<shoal_ids::worktree_ids::WorktreeNumber>> {
    let digits = (text.strip_prefix('w'))
        .filter(|digits| !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit()))?;
    Some(digits.parse().map_err(Into::into))
}

pub(in crate::cli) fn permission_assignment(
    text: &str,
) -> Result<crate::config::permissions::PermissionChange, String> {
    crate::config::permissions::PermissionChange::assigned(text)
        .map_err(|error| format!("{error:#}"))
}

#[derive(Clone)]
pub struct AgentParser;

impl clap::builder::TypedValueParser for AgentParser {
    type Value = Agent;

    fn parse_ref(
        &self,
        cmd: &clap::Command,
        arg: Option<&clap::Arg>,
        value: &std::ffi::OsStr,
    ) -> Result<Agent, clap::Error> {
        let value = value
            .to_str()
            .ok_or_else(|| clap::Error::new(clap::error::ErrorKind::InvalidUtf8).with_cmd(cmd))?;
        value.parse().map_err(|_| {
            let mut error = clap::Error::new(clap::error::ErrorKind::InvalidValue).with_cmd(cmd);
            if let Some(arg) = arg {
                error.insert(
                    clap::error::ContextKind::InvalidArg,
                    clap::error::ContextValue::String(arg.to_string()),
                );
            }
            error.insert(
                clap::error::ContextKind::InvalidValue,
                clap::error::ContextValue::String(value.to_owned()),
            );
            error.insert(
                clap::error::ContextKind::ValidValue,
                clap::error::ContextValue::Strings(crate::cli::agents::builtin_names()),
            );
            error
        })
    }

    fn possible_values(
        &self,
    ) -> Option<Box<dyn Iterator<Item = clap::builder::PossibleValue> + '_>> {
        Some(Box::new(
            crate::cli::agents::builtin_names()
                .into_iter()
                .map(clap::builder::PossibleValue::new),
        ))
    }
}
