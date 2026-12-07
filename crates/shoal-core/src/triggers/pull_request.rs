//! The `pull_request` source: open PRs of a repository that carry a label,
//! request a reviewer or are ready for review. Its input document names the
//! PR. A trigger that sets no key keys a firing by the PR's URL and head
//! commit, so each head starts one run. One that consumes its label keys it
//! by the URL alone, since each addition of the label is one request.
use anyhow::{Result, ensure};
use serde_json::json;

use super::{input::Input, launch::LaunchKeys, template::Template};
use crate::span::Span;

/// How long a run for a PR's head keeps another from starting for it, when
/// the trigger sets no `key_window` and keeps its label: as long as a PR
/// commonly stays open.
const KEY_WINDOW: Span = Span::from_secs(30 * 24 * 3600);

/// The launch's `pr` when the trigger names no issue, PR or workspace.
const MATCHED_PR: &str = "{{ pull_request.url }}";

/// Which open PRs a `pull_request` trigger matches. A PR meets every
/// condition the trigger sets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PullRequest {
    /// A label the PR carries.
    pub label: Option<String>,
    /// A login the PR requests a review from.
    pub requested_reviewer: Option<String>,
    /// Whether the PR is a draft.
    pub draft: Option<bool>,
    /// Whether a firing removes `label` from the PR once it ran.
    pub consume: bool,
}

impl PullRequest {
    pub(crate) fn new(
        label: Option<String>,
        requested_reviewer: Option<String>,
        draft: Option<bool>,
        consume: Option<bool>,
    ) -> Result<Self> {
        let blank = |value: &Option<String>| value.as_deref().is_some_and(|v| v.trim().is_empty());
        ensure!(!blank(&label), "label cannot be empty");
        ensure!(
            !blank(&requested_reviewer),
            "requested_reviewer cannot be empty"
        );
        let consume = consume.unwrap_or(false);
        ensure!(
            label.is_some() || !consume,
            "consume removes the trigger's label; set label"
        );
        Ok(Self {
            label,
            requested_reviewer,
            draft,
            consume,
        })
    }

    /// Its `label`, `requested_reviewer`, `draft` and `consume` as config
    /// writes them.
    pub(crate) fn written(&self) -> (Option<String>, Option<String>, Option<bool>, Option<bool>) {
        (
            self.label.clone(),
            self.requested_reviewer.clone(),
            self.draft,
            self.consume.then_some(true),
        )
    }

    /// How long a key keeps a repeat from running when the trigger sets no
    /// `key_window`: a head's key for as long as a PR stays open, and a
    /// consumed label's for the trigger default, which covers a crash
    /// before the label goes.
    pub(crate) fn key_window(&self) -> Span {
        match self.consume {
            true => super::KEY_WINDOW,
            false => KEY_WINDOW,
        }
    }

    /// Whether a PR with `labels`, a draft or not, meets the conditions a
    /// listing of open PRs shows.
    pub fn matches_listed(&self, labels: &[String], draft: bool) -> bool {
        let labelled = (self.label.as_deref())
            .is_none_or(|label| labels.iter().any(|l| l.eq_ignore_ascii_case(label)));
        labelled && self.draft.is_none_or(|wanted| wanted == draft)
    }

    /// The label of `pull` a firing removes: the trigger's, as the PR
    /// spells it, when the trigger consumes it.
    pub fn consumed_label<'a>(&self, pull: &'a Pull) -> Option<&'a str> {
        let label = self.label.as_deref().filter(|_| self.consume)?;
        (pull.labels.iter())
            .find(|carried| carried.eq_ignore_ascii_case(label))
            .map(String::as_str)
    }

    /// Whether `pull` meets every condition.
    pub fn matches(&self, pull: &Pull) -> bool {
        let requested = (self.requested_reviewer.as_deref()).is_none_or(|reviewer| {
            (pull.requested_reviewers.iter()).any(|login| login.eq_ignore_ascii_case(reviewer))
        });
        requested && self.matches_listed(&pull.labels, pull.draft)
    }
}

/// Start on the matched PR when `launch` names no issue, PR or workspace of
/// its own.
pub(crate) fn default_launch(launch: &mut LaunchKeys) -> Result<()> {
    if launch.issue.is_none() && launch.pr.is_none() && launch.in_space.is_none() {
        launch.pr = Some(MATCHED_PR.parse::<Template>()?);
    }
    Ok(())
}

/// An open PR as the source reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pull {
    pub number: u64,
    pub url: String,
    pub title: String,
    pub labels: Vec<String>,
    pub draft: bool,
    /// Its head branch.
    pub head: String,
    /// The commit its head branch points to.
    pub head_sha: String,
    /// Its base branch.
    pub base: String,
    /// Who opened it.
    pub author: Option<String>,
    /// The logins and teams it requests a review from.
    pub requested_reviewers: Vec<String>,
}

/// The input of the firing of the trigger `name`, whose source is
/// `source`, for `pull`: `pull_request` with its `number`, `url`, `title`,
/// `labels`, `draft`, `head`, `head_sha`, `base`, `author` and
/// `requested_reviewers`, and `trigger`.
pub fn input(name: &str, source: &PullRequest, pull: &Pull) -> Input {
    let document = json!({
        "trigger": name,
        "pull_request": {
            "number": pull.number,
            "url": pull.url,
            "title": pull.title,
            "labels": pull.labels,
            "draft": pull.draft,
            "head": pull.head,
            "head_sha": pull.head_sha,
            "base": pull.base,
            "author": pull.author,
            "requested_reviewers": pull.requested_reviewers,
        },
    });
    let default_key = match source.consume {
        true => pull.url.clone(),
        false => format!("{}@{}", pull.url, pull.head_sha),
    };
    Input {
        document,
        default_key: Some(default_key),
        request: None,
    }
}

#[cfg(test)]
mod tests;
