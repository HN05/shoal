//! What `shoal start` and `shoal contribute` start on, named by their
//! positional argument.
use std::{borrow::Cow, fmt, str::FromStr};

use anyhow::Result;
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};

use crate::forge::{
    ForgeRepo, IssueInput,
    items::{
        link::{Link, LinkKind, LinkTarget, is_item_link},
        reference::{ItemInput, ItemRef},
    },
};

/// A registered repository or a repository's URL, an issue by number or
/// URL, or a PR, CI run or branch by its link.
#[derive(Debug, Clone, PartialEq)]
pub enum StartTarget {
    /// A repository, by name, ID, path or URL.
    Repository(String),
    /// A number as given: an issue's, or a repository's name when the start
    /// names its branch or issue another way, which [`Self::decided`] reads.
    Number(String),
    Issue(ItemInput),
    Pull(ItemRef),
    /// A CI run, which the start reads to decide where it goes.
    Run(ItemRef),
    /// A branch, by its link: the repository and the branch.
    Branch {
        url: String,
        repository: ForgeRepo,
        branch: String,
    },
}

impl StartTarget {
    /// The repository a link names; none for a repository or issue number.
    pub fn linked_repository(&self) -> Option<&ForgeRepo> {
        match self {
            Self::Repository(_) | Self::Number(_) | Self::Issue(ItemInput::Number(_)) => None,
            Self::Issue(ItemInput::Url(item)) | Self::Pull(item) | Self::Run(item) => {
                Some(item.repository())
            }
            Self::Branch { repository, .. } => Some(repository),
        }
    }

    /// The target once the start knows whether a number names an issue: a
    /// number beside a branch or issue of the start's own, `names_branch`,
    /// names a repository.
    pub fn decided(self, names_branch: bool) -> Result<Self> {
        Ok(match self {
            Self::Number(number) if names_branch => Self::Repository(number),
            Self::Number(number) => Self::Issue(number.parse()?),
            target => target,
        })
    }
}

impl FromStr for StartTarget {
    type Err = anyhow::Error;

    fn from_str(input: &str) -> Result<Self> {
        let number = input
            .strip_prefix('#')
            .filter(|number| IssueInput::parse(number) == IssueInput::Number);
        match IssueInput::parse(number.unwrap_or(input)) {
            IssueInput::Number => Ok(Self::Number(number.unwrap_or(input).to_owned())),
            IssueInput::Url => link(input),
            IssueInput::Invalid => Ok(Self::Repository(input.to_owned())),
        }
    }
}

/// The target the URL `input` names: an item or branch by its link, else
/// the repository it is the URL of.
fn link(input: &str) -> Result<StartTarget> {
    let link = match Link::parse(input) {
        Ok(link) => link,
        // An item's URL says what is wrong with it.
        Err(error) if is_item_link(input) => {
            return Err(input.parse::<ItemRef>().err().unwrap_or(error));
        }
        Err(_) => return Ok(StartTarget::Repository(input.to_owned())),
    };
    Ok(match link.target {
        LinkTarget::Item(item) => match item.kind() {
            LinkKind::Issue => StartTarget::Issue(ItemInput::Url(item)),
            LinkKind::Pr => StartTarget::Pull(item),
            LinkKind::Ci => StartTarget::Run(item),
        },
        LinkTarget::Branch(branch) => StartTarget::Branch {
            url: input.to_owned(),
            repository: link.repository,
            branch,
        },
    })
}

impl fmt::Display for StartTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Repository(repository) | Self::Number(repository) => f.write_str(repository),
            Self::Issue(issue) => issue.fmt(f),
            Self::Pull(item) | Self::Run(item) => item.fmt(f),
            Self::Branch { url, .. } => f.write_str(url),
        }
    }
}

// A launch carries the target as it was typed, which parses back to it.
impl serde::Serialize for StartTarget {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> serde::Deserialize<'de> for StartTarget {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let input = String::deserialize(deserializer)?;
        input.parse().map_err(serde::de::Error::custom)
    }
}

impl JsonSchema for StartTarget {
    fn schema_name() -> Cow<'static, str> {
        "StartTarget".into()
    }

    fn schema_id() -> Cow<'static, str> {
        concat!(module_path!(), "::StartTarget").into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({ "type": "string" })
    }
}

#[cfg(test)]
mod tests;
