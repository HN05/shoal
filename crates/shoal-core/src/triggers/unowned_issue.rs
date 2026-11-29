//! The `unowned_issue` source: open issues of a repository that match its
//! conditions while no space works on them. An issue fires once it has
//! matched while unowned for the source's delay. Its input document names
//! the issue, whose URL is the key of a trigger that sets none, so each
//! issue starts at most one run per key window.
use anyhow::{Result, ensure};
use serde_json::json;
use shoal_ids::space_ids::SpaceId;

use super::{input::Input, launch::LaunchKeys, template::Template, webhook::local_time};
use crate::{span::Span, time::UnixTime};

/// How long an issue matches while unowned before it fires, when the
/// trigger sets no `delay`.
const DELAY: Span = Span::from_secs(10 * 60);

/// How long a run for an issue keeps another from starting for it, when
/// the trigger sets no `key_window`.
pub(crate) const KEY_WINDOW: Span = Span::from_secs(24 * 3600);

/// The launch's `issue` when the trigger names no issue, PR or workspace.
const MATCHED_ISSUE: &str = "{{ issue.url }}";

/// Which issues an `unowned_issue` trigger matches. When it sets both
/// conditions, an issue meets both.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnownedIssue {
    /// A label the issue carries.
    pub label: Option<String>,
    /// Whether a blocker of some space names the issue.
    pub blocking: bool,
    /// How long the issue matches while unowned before it fires.
    pub delay: Span,
}

impl UnownedIssue {
    pub(crate) fn new(
        label: Option<String>,
        blocking: Option<bool>,
        delay: Option<Span>,
    ) -> Result<Self> {
        ensure!(
            label
                .as_deref()
                .is_none_or(|label| !label.trim().is_empty()),
            "label cannot be empty"
        );
        let blocking = blocking.unwrap_or(false);
        ensure!(
            label.is_some() || blocking,
            "on = \"unowned_issue\" needs label, blocking = true or both"
        );
        Ok(Self {
            label,
            blocking,
            delay: delay.unwrap_or(DELAY),
        })
    }

    /// Its `label`, `blocking` and `delay` as config writes them.
    pub(crate) fn written(&self) -> (Option<String>, Option<bool>, Option<Span>) {
        (
            self.label.clone(),
            self.blocking.then_some(true),
            Some(self.delay),
        )
    }
}

/// Start on the matched issue when `launch` names no issue, PR or
/// workspace of its own.
pub(crate) fn default_launch(launch: &mut LaunchKeys) -> Result<()> {
    if launch.issue.is_none() && launch.pr.is_none() && launch.in_space.is_none() {
        launch.issue = Some(MATCHED_ISSUE.parse::<Template>()?);
    }
    Ok(())
}

/// An open issue the source matched while unowned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Matched {
    pub number: u64,
    pub url: String,
    pub title: String,
    pub labels: Vec<String>,
    /// The spaces whose blockers name it.
    pub blocked_spaces: Vec<SpaceId>,
    /// When it last began to match while unowned.
    pub unowned_since: UnixTime,
}

/// The input of the firing of the trigger `name` for `issue`: `issue`
/// with its `number`, `url`, `title` and `labels`, `unowned_since`,
/// `blocked_spaces` and `trigger`.
pub fn input(name: &str, issue: &Matched) -> Input {
    let document = json!({
        "trigger": name,
        "issue": {
            "number": issue.number,
            "url": issue.url,
            "title": issue.title,
            "labels": issue.labels,
        },
        "unowned_since": local_time(issue.unowned_since),
        "blocked_spaces": issue.blocked_spaces,
    });
    Input {
        document,
        default_key: Some(issue.url.clone()),
        request: None,
    }
}

#[cfg(test)]
mod tests;
