use anyhow::{Context, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_refs::{BranchName, CommitId};

use crate::{
    ForgeRepo,
    items::{action::MergeMethod, link::ItemKind},
};
use shoal_states::states;

states!(ItemState {
    Open => "open",
    Closed => "closed",
    Merged => "merged",
});

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Item {
    pub kind: ItemKind,
    pub number: u64,
    pub url: crate::items::reference::ItemRef,
    pub title: String,
    pub state: ItemState,
    pub labels: Vec<String>,
    #[serde(default)]
    pub assignees: Vec<String>,
    #[serde(default)]
    pub milestone: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr: Option<PrSummary>,
}

impl Item {
    pub fn selector(&self) -> shoal_selectors::Selector {
        self.kind.selector(self.number)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PrSummary {
    pub head: BranchName,
    pub base: BranchName,
    pub draft: bool,
    /// The commit its head branch points to, where the listing reports it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head_commit: Option<CommitId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Opened {
    #[serde(flatten)]
    pub item: Item,
    pub created: bool,
    pub linked: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blockers: Vec<crate::items::dependency::IssueBlocker>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Current {
    pub item: Item,
    /// GitHub's GraphQL ID, which its draft mutations take.
    pub node_id: Option<String>,
    pub head_repository: Option<String>,
    pub maintainer_edits: Option<bool>,
    pub body: String,
    pub comments: Option<u64>,
    pub author: Option<String>,
    pub head_sha: Option<CommitId>,
    pub base_sha: Option<CommitId>,
    pub merge_commit: Option<CommitId>,
    /// Forgejo reports none for drafts.
    pub conflict: Option<bool>,
    /// Whether GitHub would merge the open PR now, which makes it refuse an
    /// automatic merge.
    pub merges_now: bool,
    /// On GitHub the users and teams with a review request, on Forgejo also
    /// those with a verdict, on GitLab its reviewers by username and on
    /// Bitbucket by account ID.
    pub reviewers: Vec<String>,
    /// GitLab user IDs by username, which its reviewer and assignee changes
    /// take.
    pub user_ids: std::collections::BTreeMap<String, u64>,
    pub milestone_id: Option<u64>,
    pub merge_style: Option<String>,
    /// The labels a Forgejo edit's added exclusive labels replace.
    pub replaced_labels: Vec<String>,
}

impl Current {
    pub fn head_in(&self, repo: &ForgeRepo) -> bool {
        self.head_repository
            .as_deref()
            .is_some_and(|path| path.eq_ignore_ascii_case(&repo.path))
    }

    pub fn local_head_branch(&self, repo: &ForgeRepo) -> Option<BranchName> {
        let pr = self.item.pr.as_ref()?;
        self.head_in(repo).then(|| pr.head.clone())
    }

    pub fn read_head(&self) -> Result<&str> {
        self.head_sha
            .as_ref()
            .map(CommitId::as_str)
            .context("the forge did not report the PR's head commit")
    }

    pub fn merge_style(&self, method: Option<MergeMethod>) -> Result<&str> {
        match method {
            Some(method) => Ok(method.as_str()),
            None => (self.merge_style.as_deref())
                .context("the forge did not report how the repository merges PRs; pass --method"),
        }
    }
}

impl ForgeRepo {
    pub fn item_url(
        &self,
        kind: ItemKind,
        number: u64,
    ) -> Result<crate::items::reference::ItemRef> {
        crate::items::reference::ItemRef::numbered(self, kind.into(), number)
    }
}

pub fn unmarkable_reason(
    state: ItemState,
    pull_head: Option<&str>,
    head: Option<&str>,
) -> Option<String> {
    if state != ItemState::Open {
        return Some(format!("the PR is {state}"));
    }
    match (pull_head, head) {
        (None, _) => Some("the forge reports no head commit".into()),
        (Some(pull), Some(head)) if pull != head => Some(format!(
            "its head on the forge is {}, not HEAD {}",
            short(pull),
            short(head)
        )),
        _ => None,
    }
}

fn short(commit: &str) -> &str {
    commit.get(..12).unwrap_or(commit)
}

#[cfg(test)]
mod tests;
