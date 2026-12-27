use anyhow::{Result, bail};
use clap::Args;
use shoal_protocol::space_names::SpaceSelector;
use shoal_selectors::{Current, Query, Refusal};

use super::ItemArg;
use crate::forge::{
    IssueInput,
    items::{
        link::ItemKind,
        reference::{ItemInput, ItemRef},
    },
};

/// A space as a command line names it: its selector, ID or `-`, a set of
/// spaces such as `m1/s`, an issue or PR URL or `pr.`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpaceArg {
    Space(SpaceSelector),
    Set(shoal_selectors::Set),
    Item(SpaceItem),
}

/// An issue or PR selects the spaces that opened it or have it assigned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpaceItem {
    pub kind: ItemKind,
    pub input: ItemArg,
}

impl SpaceArg {
    pub fn parse(text: &str) -> Result<Self> {
        if matches!(Current::parse(text), Some(Ok(Current::Pr))) {
            return Ok(Self::Item(SpaceItem {
                kind: ItemKind::Pr,
                input: ItemArg::CurrentPr,
            }));
        }
        if IssueInput::parse(text) != IssueInput::Url {
            match SpaceSelector::POSITION.parse_query(text) {
                Ok(Query::Set(set)) => return Ok(Self::Set(set)),
                Err(refusal @ Refusal::SetKind { .. }) => bail!(refusal),
                _ => {}
            }
            return match SpaceSelector::parse(text) {
                Ok(selector) => Ok(Self::Space(selector)),
                Err(error) => bail!("{error:#}; {SELECTED_BY}"),
            };
        }
        let item: ItemRef = text.parse()?;
        match item.kind().item() {
            Some(kind) => Ok(Self::Item(SpaceItem {
                kind,
                input: ItemArg::Named(ItemInput::Url(item)),
            })),
            None => bail!("{SELECTED_BY}; a CI run selects none"),
        }
    }

    /// The space's own selector, which an issue or PR is not.
    pub fn selector(&self) -> Option<&SpaceSelector> {
        match self {
            Self::Space(selector) => Some(selector),
            Self::Set(_) | Self::Item(_) => None,
        }
    }
}

const SELECTED_BY: &str = "a space is selected by its selector, such as s3, its ID, a set of spaces, such as m1/s, or an issue or PR URL";

impl From<SpaceSelector> for SpaceArg {
    fn from(selector: SpaceSelector) -> Self {
        Self::Space(selector)
    }
}

impl std::fmt::Display for SpaceArg {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Space(selector) => selector.fmt(f),
            Self::Set(set) => set.fmt(f),
            Self::Item(item) => item.fmt(f),
        }
    }
}

impl std::fmt::Display for SpaceItem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.input {
            ItemArg::Named(input) => f.write_str(&shoal_protocol::entities::item_text(
                self.kind.into(),
                input,
            )),
            ItemArg::CurrentPr => Current::Pr.fmt(f),
        }
    }
}

impl std::str::FromStr for SpaceArg {
    type Err = anyhow::Error;

    fn from_str(text: &str) -> Result<Self> {
        Self::parse(text)
    }
}

impl clap::builder::ValueParserFactory for SpaceArg {
    type Parser = fn(&str) -> Result<Self>;

    fn value_parser() -> Self::Parser {
        Self::parse
    }
}

// `--pr` and `--issue`, which select a space by the PR or issue whose own
// work it is, for a command whose space argument they stand in for. A doc
// comment here would become the description of each command that flattens it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Args)]
pub struct ItemSpace {
    /// Select the space that opened this PR or has it assigned.
    #[arg(long, value_name = "NUMBER_OR_URL", value_parser = super::pull_input, conflicts_with = "issue")]
    pub pr: Option<ItemArg>,
    /// Select the space that opened this issue or has it assigned.
    #[arg(short = 'i', long, value_name = "NUMBER_OR_URL", value_parser = super::issue_input)]
    pub issue: Option<ItemInput>,
}

impl ItemSpace {
    /// The flags as a command line spells them, which a handover that names
    /// the resolved space instead drops.
    pub const FLAGS: [&str; 3] = ["--pr", "--issue", "-i"];

    /// Refuses the flags beside `named`, which is no space.
    pub fn ensure_unused(&self, named: &impl std::fmt::Display) -> Result<()> {
        anyhow::ensure!(
            self.pr.is_none() && self.issue.is_none(),
            "--pr and --issue select a space, which {named} replaces"
        );
        Ok(())
    }

    /// The space `given`, else the one these flags name. Refuses both, since
    /// the flags stand in for the space argument.
    pub fn or(self, given: Option<SpaceArg>) -> Result<Option<SpaceArg>> {
        match (given, self.item()) {
            (Some(given), Some(item)) => {
                bail!(
                    "pass the space {given} or --{}, not both",
                    item.kind.as_str()
                )
            }
            (given, item) => Ok(given.or(item.map(SpaceArg::Item))),
        }
    }

    pub fn and(self, mut given: Vec<SpaceArg>) -> Vec<SpaceArg> {
        given.extend(self.item().map(SpaceArg::Item));
        given
    }

    fn item(self) -> Option<SpaceItem> {
        let item = |kind, input| SpaceItem { kind, input };
        (self.pr.map(|input| item(ItemKind::Pr, input))).or_else(|| {
            self.issue
                .map(|input| item(ItemKind::Issue, ItemArg::Named(input)))
        })
    }
}

#[cfg(test)]
mod tests;
