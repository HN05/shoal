//! Which item or repository a pasted forge link names, read without a
//! request. A link names its forge by its routes.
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
    /// The kind's name in a sentence, as in `no PR selected`.
    pub fn noun(self) -> &'static str {
        match self {
            Self::Issue => "issue",
            Self::Pr => "PR",
        }
    }

    /// The selector of this kind's item numbered `number` in the reader's
    /// repository, such as `pr12`.
    pub fn selector(self, number: u64) -> Selector {
        LinkKind::from(self).selector(number)
    }

    /// The kind's name as a heading or a label of its own.
    pub fn title(self) -> &'static str {
        match self {
            Self::Issue => "Issue",
            Self::Pr => "PR",
        }
    }

    /// What a forge needs to assign items of this kind.
    pub fn assignees_capability(self) -> Capability {
        match self {
            Self::Issue => Capability::IssueAssignees,
            Self::Pr => Capability::PrAssignees,
        }
    }

    /// What a forge needs to set the milestone of items of this kind.
    pub fn milestones_capability(self) -> Capability {
        match self {
            Self::Issue => Capability::IssueMilestones,
            Self::Pr => Capability::PrMilestones,
        }
    }
}

shoal_states::states!(
    /// What a workspace links and a selection names: an issue, a PR or a CI
    /// run. Only issues and PRs are items of the forge's item API.
    LinkKind: Variants {
        Issue => "issue",
        Pr => "pr",
        /// A CI workflow run.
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
    /// The issue or PR kind, or `None` for a run.
    pub fn item(self) -> Option<ItemKind> {
        match self {
            Self::Issue => Some(ItemKind::Issue),
            Self::Pr => Some(ItemKind::Pr),
            Self::Ci => None,
        }
    }

    /// The kind's name in a sentence, as in `no CI run selected`.
    pub fn noun(self) -> &'static str {
        match self.item() {
            Some(kind) => kind.noun(),
            None => "CI run",
        }
    }

    /// The kind a selector of this kind's items names.
    pub fn selector_kind(self) -> Kind {
        match self {
            Self::Issue => Kind::Issue,
            Self::Pr => Kind::Pr,
            Self::Ci => Kind::Ci,
        }
    }

    /// The selector of this kind's item `item`, such as `r3/pr12`.
    pub fn item_selector(self, item: RepositoryItem) -> Selector {
        match self {
            Self::Issue => Selector::Issue(item),
            Self::Pr => Selector::Pr(item),
            Self::Ci => Selector::Ci(item),
        }
    }

    /// The selector of this kind's item numbered `number` in the reader's
    /// repository, such as `ci2765`.
    pub fn selector(self, number: u64) -> Selector {
        self.item_selector(RepositoryItem {
            repository: None,
            number,
        })
    }

    /// The kind's name as a heading or a label of its own.
    pub fn title(self) -> &'static str {
        match self.item() {
            Some(kind) => kind.title(),
            None => "CI run",
        }
    }
}

/// The issues, PRs or CI runs a command names: every linked item, those of
/// one kind, or one item.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct Selection {
    /// Missing for every kind, or for a number the CLI has yet to classify.
    pub kind: Option<LinkKind>,
    pub input: Option<ItemInput>,
}

/// Whether `input` is an issue, PR or branch URL of any forge, rather than a
/// repository.
pub fn is_item_link(input: &str) -> bool {
    IssueInput::parse(input) == IssueInput::Url
        && ForgeKind::ALL.iter().any(|forge| forge.links_item(input))
}

impl ForgeRepo {
    /// The number and canonical URL of the `kind` item `input`, its number
    /// or URL, names.
    pub fn item(&self, kind: LinkKind, input: &str) -> Result<(u64, String)> {
        match kind {
            LinkKind::Issue => self.issue(input).map(|(number, url)| (number.get(), url)),
            LinkKind::Pr => self.pull(input).map(|(number, url)| (number.get(), url)),
            LinkKind::Ci => self.run(input).map(|(number, url)| (number.get(), url)),
        }
    }

    /// The URL of the `kind` item numbered `number` in this repository.
    pub fn numbered_url(&self, kind: LinkKind, number: u64) -> Result<String> {
        Ok(match kind {
            LinkKind::Issue => self.kind.issue_route().url_of(self, number),
            LinkKind::Pr => self.kind.pull_route().url_of(self, number),
            LinkKind::Ci => self.run_url(crate::numbers::RunNumber::new(number))?,
        })
    }

    /// The repository a `kind` item URL belongs to.
    pub fn from_item_url(kind: LinkKind, url: &str) -> Result<Self> {
        let (repository, routed) = item_repository(kind, url)?;
        Self::parse_linked(repository, &routed)
    }
}

/// The repository URL of a `kind` item URL, and the forges whose items use
/// its route.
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

/// The repository URL that `url` gives before one of the routes `route_of`
/// gives each forge, and the forges that use that route. Of the routes
/// `url` has, the one that ends last is taken, and of those that end there
/// the longest, as GitLab's `/-/issues/` over `/issues/`.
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
    /// An issue, PR or CI run.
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

/// The repository and the encoded branch a branch URL names, split at the
/// first forge's branch route that leaves a repository before it. Another
/// forge's route may appear inside a branch name or a group, as `/tree/`
/// does in `/src/branch/fix/tree/x`, so a route that contains another one,
/// as `/-/tree/` contains `/tree/`, is tried before it.
fn branch_link(url: &str) -> Option<(ForgeRepo, &str)> {
    let mut forges = ForgeKind::ALL.to_vec();
    forges.sort_by_key(|forge| std::cmp::Reverse(contained_routes(*forge)));
    forges.into_iter().find_map(|forge| {
        let (repository, branch) = url.split_once(forge.branch_route())?;
        let repository = ForgeRepo::parse_linked(repository, &[forge]).ok()?;
        Some((repository, branch))
    })
}

/// How many other forges' branch routes `forge`'s contains.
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
