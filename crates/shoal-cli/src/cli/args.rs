//! Clap definitions of the commands' arguments.
pub mod approvals;
pub mod changes;
pub mod ci;
pub mod coordination;
pub mod create;
pub mod integration;
pub mod internal;
pub mod items;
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
use shoal_protocol::{hub::MachineSelector, space_names::SpaceSelector};
use shoal_selectors::{Kind, Position};
use space_arg::SpaceArg;

#[derive(Debug, Default, Args)]
pub struct ConfirmationArgs {
    /// Confirm without prompting.
    #[arg(short = 'y', long)]
    pub yes: bool,
}

#[derive(Debug, Default)]
pub struct SpaceFilter {
    pub space: Option<SpaceSelector>,
    pub all: bool,
}

/// The spaces a command that acts on several takes, as [`SpaceTargetArgs`]
/// select them once an issue or PR is resolved to its space.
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
    /// Model the agent runs with, overriding [agents.<name>] model and [agent] model.
    #[arg(long, value_parser = clap::builder::NonEmptyStringValueParser::new())]
    pub model: Option<String>,
    /// Reasoning effort the agent runs with, overriding [agents.<name>] effort and [agent] effort.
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

/// An issue or PR argument of a command that acts on either: its selector,
/// such as `i42` or `pr42`, or its URL. The command checks its kind.
pub(in crate::cli) fn item_input(
    input: &str,
) -> Result<crate::forge::items::reference::ItemInput, String> {
    use crate::forge::items::link::LinkKind;
    let kinds = [LinkKind::Issue, LinkKind::Pr];
    match crate::forge::IssueInput::parse(input) {
        crate::forge::IssueInput::Url => input.parse().map_err(|error| format!("{error:#}")),
        _ => numbered_input(input, Position::of(&[Kind::Issue, Kind::Pr]), &kinds),
    }
}

pub(in crate::cli) fn issue_input(
    input: &str,
) -> Result<crate::forge::items::reference::ItemInput, String> {
    kind_input(input, crate::forge::items::link::LinkKind::Issue)
}

pub(in crate::cli) fn pull_input(
    input: &str,
) -> Result<crate::forge::items::reference::ItemInput, String> {
    kind_input(input, crate::forge::items::link::LinkKind::Pr)
}

/// A CI run argument: its selector, such as `ci2765` or `2765`, the number
/// in its web URL, or the URL.
pub(in crate::cli) fn run_input(
    input: &str,
) -> Result<crate::forge::items::reference::ItemInput, String> {
    kind_input(input, crate::forge::items::link::LinkKind::Ci)
}

/// The prefix of a selector of `kind`'s items.
pub(in crate::cli) fn selector_kind(kind: crate::forge::items::link::LinkKind) -> Kind {
    use crate::forge::items::link::LinkKind;
    match kind {
        LinkKind::Issue => Kind::Issue,
        LinkKind::Pr => Kind::Pr,
        LinkKind::Ci => Kind::Ci,
    }
}

/// An argument that takes only `kind`'s items: their URL, or a selector of
/// the kind, where a bare number is the kind's.
fn kind_input(
    input: &str,
    kind: crate::forge::items::link::LinkKind,
) -> Result<crate::forge::items::reference::ItemInput, String> {
    use crate::forge::{IssueInput, items::reference::ItemRef};
    match IssueInput::parse(input) {
        IssueInput::Url => ItemRef::parse_kind(kind, input)
            .map(Into::into)
            .map_err(|error| format!("{error:#}")),
        _ => {
            let position = match kind {
                crate::forge::items::link::LinkKind::Issue => Position::of(&[Kind::Issue]),
                crate::forge::items::link::LinkKind::Pr => Position::of(&[Kind::Pr]),
                crate::forge::items::link::LinkKind::Ci => Position::of(&[Kind::Ci]),
            };
            numbered_input(input, position, &[kind])
        }
    }
}

/// The number of the item `input` selects at `position`, which takes
/// `kinds`, in the repository the command acts in. A selector that names
/// its repository is refused, since these arguments take only the
/// repository's own items or URLs.
fn numbered_input(
    input: &str,
    position: Position,
    kinds: &[crate::forge::items::link::LinkKind],
) -> Result<crate::forge::items::reference::ItemInput, String> {
    use crate::forge::items::reference::ItemInput;
    use shoal_selectors::Selector;
    match position
        .parse(input)
        .map_err(|refusal| refusal.to_string())?
    {
        Selector::Issue(item) | Selector::Pr(item) | Selector::Ci(item)
            if item.repository.is_none() && item.number > 0 =>
        {
            Ok(ItemInput::Number(item.number))
        }
        Selector::Issue(item) | Selector::Pr(item) | Selector::Ci(item)
            if item.repository.is_some() =>
        {
            let nouns: Vec<_> = kinds.iter().map(|kind| kind.noun()).collect();
            Err(format!(
                "`{input}` names its repository: this takes a {} of the repository the command acts in, without it, or any by its URL",
                nouns.join(" or ")
            ))
        }
        _ => Err(format!("`{input}` names no item: numbers start at 1")),
    }
}

/// Parse one `--permission KEY=VALUE`. `KEY=mode` drops the key's value.
pub(in crate::cli) fn permission_assignment(
    text: &str,
) -> Result<crate::config::permissions::PermissionChange, String> {
    crate::config::permissions::PermissionChange::assigned(text)
        .map_err(|error| format!("{error:#}"))
}

/// clap parser for [`Agent`] that also advertises its values for completion.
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
