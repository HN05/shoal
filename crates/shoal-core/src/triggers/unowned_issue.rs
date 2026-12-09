use anyhow::{Result, ensure};
use serde_json::json;
use shoal_ids::space_ids::SpaceId;

use super::{input::Input, launch::LaunchKeys, template::Template, webhook::local_time};
use crate::{span::Span, time::UnixTime};

const DELAY: Span = Span::from_secs(10 * 60);

pub(crate) const KEY_WINDOW: Span = Span::from_secs(24 * 3600);

const MATCHED_ISSUE: &str = "{{ issue.url }}";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnownedIssue {
    pub label: Option<String>,
    pub blocking: bool,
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

    pub(crate) fn written(&self) -> (Option<String>, Option<bool>, Option<Span>) {
        (
            self.label.clone(),
            self.blocking.then_some(true),
            Some(self.delay),
        )
    }
}

pub(crate) fn default_launch(launch: &mut LaunchKeys) -> Result<()> {
    if launch.issue.is_none() && launch.pr.is_none() && launch.in_space.is_none() {
        launch.issue = Some(MATCHED_ISSUE.parse::<Template>()?);
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Matched {
    pub number: u64,
    pub url: String,
    pub title: String,
    pub labels: Vec<String>,
    pub blocked_spaces: Vec<SpaceId>,
    pub unowned_since: UnixTime,
}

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
