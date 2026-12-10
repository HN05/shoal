use anyhow::{Context, Result, ensure};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_selectors::{Kind, RepositoryItem, Selector};

use crate::{
    ForgeRepo, IssueInput,
    backends::{ForgeKind, Routes},
    capability::Capability,
    items::reference::{ItemInput, ItemRef},
    repo::locator::{ISSUE_URL, PULL_URL, item_path},
};

shoal_states::states!(ItemKind {
    Issue => "issue",
    Pr => "pr",
});

impl ItemKind {
    pub fn noun(self) -> &'static str {
        match self {
            Self::Issue => "issue",
            Self::Pr => "PR",
        }
    }

    pub fn selector(self, number: u64) -> Selector {
        LinkKind::from(self).selector(number)
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Issue => "Issue",
            Self::Pr => "PR",
        }
    }

    pub fn assignees_capability(self) -> Capability {
        match self {
            Self::Issue => Capability::IssueAssignees,
            Self::Pr => Capability::PrAssignees,
        }
    }

    pub fn milestones_capability(self) -> Capability {
        match self {
            Self::Issue => Capability::IssueMilestones,
            Self::Pr => Capability::PrMilestones,
        }
    }
}

shoal_states::states!(
    LinkKind: Variants {
        Issue => "issue",
        Pr => "pr",
        Ci => "ci",
    }
);

impl From<ItemKind> for LinkKind {
    fn from(kind: ItemKind) -> Self {
        match kind {
            ItemKind::Issue => Self::Issue,
            ItemKind::Pr => Self::Pr,
        }
    }
}

impl LinkKind {
    pub fn item(self) -> Option<ItemKind> {
        match self {
            Self::Issue => Some(ItemKind::Issue),
            Self::Pr => Some(ItemKind::Pr),
            Self::Ci => None,
        }
    }

    pub fn noun(self) -> &'static str {
        match self.item() {
            Some(kind) => kind.noun(),
            None => "CI run",
        }
    }

    pub fn selector_kind(self) -> Kind {
        match self {
            Self::Issue => Kind::Issue,
            Self::Pr => Kind::Pr,
            Self::Ci => Kind::Ci,
        }
    }

    pub fn item_selector(self, item: RepositoryItem) -> Selector {
        match self {
            Self::Issue => Selector::Issue(item),
            Self::Pr => Selector::Pr(item),
            Self::Ci => Selector::Ci(item),
        }
    }

    pub fn selector(self, number: u64) -> Selector {
        self.item_selector(RepositoryItem {
            repository: None,
            number,
        })
    }

    pub fn title(self) -> &'static str {
        match self.item() {
            Some(kind) => kind.title(),
            None => "CI run",
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct Selection {
    pub kind: Option<LinkKind>,
    pub input: Option<ItemInput>,
}

pub fn is_item_link(input: &str) -> bool {
    IssueInput::parse(input) == IssueInput::Url
        && ForgeKind::ALL.iter().any(|forge| forge.links_item(input))
}

impl ForgeRepo {
    pub fn item(&self, kind: LinkKind, input: &str) -> Result<(u64, String)> {
        match kind {
            LinkKind::Issue => self.issue(input).map(|(number, url)| (number.get(), url)),
            LinkKind::Pr => self.pull(input).map(|(number, url)| (number.get(), url)),
            LinkKind::Ci => self.run(input).map(|(number, url)| (number.get(), url)),
        }
    }

    pub fn numbered_url(&self, kind: LinkKind, number: u64) -> Result<String> {
        Ok(match kind {
            LinkKind::Issue => self.kind.issue_route().url_of(self, number),
            LinkKind::Pr => self.kind.pull_route().url_of(self, number),
            LinkKind::Ci => self.run_url(crate::numbers::RunNumber::new(number))?,
        })
    }

    pub fn from_item_url(kind: LinkKind, url: &str) -> Result<Self> {
        let (repository, routed) = item_repository(kind, url)?;
        Self::parse_linked(repository, &routed)
    }
}

fn item_repository(kind: LinkKind, url: &str) -> Result<(&str, Vec<ForgeKind>)> {
    match kind {
        LinkKind::Issue => {
            locate(item_path(url), |forge| Some(forge.issue_route().marker())).context(ISSUE_URL)
        }
        LinkKind::Pr => {
            locate(item_path(url), |forge| Some(forge.pull_route().marker())).context(PULL_URL)
        }
        LinkKind::Ci => locate(url, |forge| forge.run_route()).context("expected a CI run URL"),
    }
}

/// Of the routes `url` has, the one that ends last is taken, and of those
/// that end there the longest, as GitLab's `/-/issues/` over `/issues/`.
fn locate(
    url: &str,
    route_of: impl Fn(ForgeKind) -> Option<&'static str>,
) -> Option<(&str, Vec<ForgeKind>)> {
    let routes: Vec<_> = ForgeKind::ALL
        .iter()
        .filter_map(|&forge| Some((forge, route_of(forge)?)))
        .collect();
    let (repository, route) = routes
        .iter()
        .filter_map(|&(_, route)| Some((url.rsplit_once(route)?.0, route)))
        .max_by_key(|(repository, route)| (repository.len() + route.len(), route.len()))?;
    let users = routes
        .iter()
        .filter(|(_, other)| *other == route)
        .map(|&(forge, _)| forge)
        .collect();
    Some((repository, users))
}

pub struct Link {
    pub repository: ForgeRepo,
    pub target: LinkTarget,
}

pub enum LinkTarget {
    Item(ItemRef),
    Branch(String),
}

impl Link {
    pub fn parse(input: &str) -> Result<Self> {
        ensure!(
            IssueInput::parse(input) == IssueInput::Url,
            "expected an issue, PR, CI run or branch URL"
        );
        if let Ok(item) = input.parse::<ItemRef>() {
            return Ok(Self {
                repository: item.repository().clone(),
                target: LinkTarget::Item(item),
            });
        }
        let (repository, branch) =
            branch_link(item_path(input)).context("expected an issue, PR, CI run or branch URL")?;
        let branch = decode_branch(branch)?;
        ensure!(!branch.is_empty(), "branch URL has no branch");
        Ok(Self {
            repository,
            target: LinkTarget::Branch(branch),
        })
    }
}

/// Another forge's route may appear inside a branch name or a group, as
/// `/tree/` does in `/src/branch/fix/tree/x`, so a route that contains
/// another one, as `/-/tree/` contains `/tree/`, is tried before it.
fn branch_link(url: &str) -> Option<(ForgeRepo, &str)> {
    let mut forges = ForgeKind::ALL.to_vec();
    forges.sort_by_key(|forge| std::cmp::Reverse(contained_routes(*forge)));
    forges.into_iter().find_map(|forge| {
        let (repository, branch) = url.split_once(forge.branch_route())?;
        let repository = ForgeRepo::parse_linked(repository, &[forge]).ok()?;
        Some((repository, branch))
    })
}

fn contained_routes(forge: ForgeKind) -> usize {
    let route = forge.branch_route();
    ForgeKind::ALL
        .iter()
        .filter(|other| **other != forge && route.contains(other.branch_route()))
        .count()
}

pub fn decode_branch(input: &str) -> Result<String> {
    let mut bytes = Vec::new();
    let mut input = input.bytes();
    while let Some(byte) = input.next() {
        bytes.push(if byte == b'%' {
            let high = input.next().and_then(|byte| (byte as char).to_digit(16));
            let low = input.next().and_then(|byte| (byte as char).to_digit(16));
            (high.context("invalid branch URL escape")? * 16
                + low.context("invalid branch URL escape")?) as u8
        } else {
            byte
        });
    }
    String::from_utf8(bytes).context("branch URL is not UTF-8")
}

#[cfg(test)]
mod tests;
