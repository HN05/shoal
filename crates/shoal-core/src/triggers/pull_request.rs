//! A trigger that consumes its label has no default key, since each addition of
//! the label is one request.
use anyhow::{Result, ensure};
use serde_json::json;

use super::{input::Input, launch::LaunchKeys, template::Template};
use crate::span::Span;

/// The window lasts as long as a PR commonly stays open.
pub(crate) const KEY_WINDOW: Span = Span::from_secs(30 * 24 * 3600);

const MATCHED_PR: &str = "{{ pull_request.url }}";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PullRequest {
    pub label: Option<String>,
    pub requested_reviewer: Option<String>,
    pub draft: Option<bool>,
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

    pub(crate) fn written(&self) -> (Option<String>, Option<String>, Option<bool>, Option<bool>) {
        (
            self.label.clone(),
            self.requested_reviewer.clone(),
            self.draft,
            self.consume.then_some(true),
        )
    }

    pub fn carries_label(&self, labels: &[String]) -> bool {
        (self.label.as_deref())
            .is_none_or(|label| labels.iter().any(|l| l.eq_ignore_ascii_case(label)))
    }

    pub fn matches_listed(&self, labels: &[String], draft: bool) -> bool {
        self.carries_label(labels) && self.draft.is_none_or(|wanted| wanted == draft)
    }

    pub fn consumed_label<'a>(&self, pull: &'a Pull) -> Option<&'a str> {
        let label = self.label.as_deref().filter(|_| self.consume)?;
        (pull.labels.iter())
            .find(|carried| carried.eq_ignore_ascii_case(label))
            .map(String::as_str)
    }

    pub fn matches(&self, pull: &Pull) -> bool {
        let requested = (self.requested_reviewer.as_deref()).is_none_or(|reviewer| {
            (pull.requested_reviewers.iter()).any(|login| login.eq_ignore_ascii_case(reviewer))
        });
        requested && self.matches_listed(&pull.labels, pull.draft)
    }
}

pub(crate) fn default_launch(launch: &mut LaunchKeys) -> Result<()> {
    if launch.issue.is_none() && launch.pr.is_none() && launch.in_space.is_none() {
        launch.pr = Some(MATCHED_PR.parse::<Template>()?);
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pull {
    pub number: u64,
    pub url: String,
    pub title: String,
    pub labels: Vec<String>,
    pub draft: bool,
    pub head: String,
    pub head_sha: String,
    pub base: String,
    pub author: Option<String>,
    pub requested_reviewers: Vec<String>,
}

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
    let default_key = (!source.consume).then(|| format!("{}@{}", pull.url, pull.head_sha));
    Input {
        document,
        default_key,
        request: None,
    }
}

#[cfg(test)]
mod tests;
