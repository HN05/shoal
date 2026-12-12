//! What `shoal diff` shows the changes of: a space, or a PR as its forge
//! serves its diff.
use anyhow::{Result, bail};
use shoal_ids::repository_ids::RepositoryNumber;
use shoal_protocol::space_names::SpaceSelector;
use shoal_selectors::{Current, Kind, Position, Selector};

use crate::{
    cli::args::{items::NamedItem, space_arg::SpaceArg},
    forge::{
        IssueInput,
        items::{
            link::LinkKind,
            reference::{ItemInput, ItemRef},
        },
    },
};

#[derive(Debug, Clone, PartialEq)]
pub enum DiffTarget {
    Space(SpaceArg),
    /// The PR a selector or URL names, else the space's linked one.
    Pr(Option<NamedItem>),
    /// The current space's PR, `pr.`, which the daemon resolves.
    CurrentPr,
}

impl DiffTarget {
    /// The position takes a space and a PR, so a selector needs its
    /// prefix: `s3`, `pr12`.
    const POSITION: Position = Position::of(&[Kind::Space, Kind::Pr]);

    /// What `text` names: `pr` alone for the linked PR, a PR's selector or
    /// URL, else a space as [`SpaceArg`] reads it, such as its selector, ID
    /// or an issue's URL.
    pub fn parse(text: &str) -> Result<Self> {
        if text == Kind::Pr.prefix() {
            return Ok(Self::Pr(None));
        }
        if IssueInput::parse(text) == IssueInput::Url {
            let item: ItemRef = text.parse()?;
            return match item.kind() {
                LinkKind::Pr => Ok(Self::pull(ItemInput::Url(item), None)),
                _ => SpaceArg::parse(text).map(Self::Space),
            };
        }
        if text == SpaceSelector::PREVIOUS || uuid::Uuid::try_parse(text).is_ok() {
            return SpaceArg::parse(text).map(Self::Space);
        }
        if let Some(current) = Self::POSITION.parse_current(text) {
            return match current? {
                Current::Pr => Ok(Self::CurrentPr),
                _ => SpaceArg::parse(text).map(Self::Space),
            };
        }
        match Self::POSITION.parse(text)? {
            Selector::Space(_) => SpaceArg::parse(text).map(Self::Space),
            Selector::Pr(item) => Ok(Self::pull(ItemInput::Number(item.number), item.repository)),
            other => bail!("{other} is neither a space nor a PR"),
        }
    }
}

impl DiffTarget {
    fn pull(input: ItemInput, repository: Option<RepositoryNumber>) -> Self {
        Self::Pr(Some(NamedItem {
            kind: LinkKind::Pr,
            input,
            repository,
        }))
    }
}

impl From<SpaceArg> for DiffTarget {
    fn from(space: SpaceArg) -> Self {
        Self::Space(space)
    }
}

/// Arguments parse as text someone typed.
impl clap::builder::ValueParserFactory for DiffTarget {
    type Parser = fn(&str) -> Result<Self>;

    fn value_parser() -> Self::Parser {
        Self::parse
    }
}

#[cfg(test)]
mod tests;
