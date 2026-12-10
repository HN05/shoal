//! What `shoal diff` shows the changes of: a space, or a PR as its forge
//! serves its diff.
use anyhow::{Result, bail, ensure};
use shoal_protocol::space_names::SpaceSelector;
use shoal_selectors::{Kind, Position, Selector};

use crate::{
    cli::args::space_arg::SpaceArg,
    forge::{
        IssueInput,
        items::{
            link::LinkKind,
            reference::{ItemInput, ItemRef},
        },
    },
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiffTarget {
    Space(SpaceArg),
    /// The PR a number or URL names, else the space's linked one.
    Pr(Option<ItemInput>),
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
                LinkKind::Pr => Ok(Self::Pr(Some(ItemInput::Url(item)))),
                _ => SpaceArg::parse(text).map(Self::Space),
            };
        }
        if text == SpaceSelector::PREVIOUS || uuid::Uuid::try_parse(text).is_ok() {
            return SpaceArg::parse(text).map(Self::Space);
        }
        match Self::POSITION.parse(text)? {
            Selector::Space(_) => SpaceArg::parse(text).map(Self::Space),
            Selector::Pr(item) => {
                ensure!(
                    item.repository.is_none(),
                    "{text}: name a PR of the repository diff runs in, or by its URL"
                );
                Ok(Self::Pr(Some(ItemInput::Number(item.number))))
            }
            other => bail!("{other} is neither a space nor a PR"),
        }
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
