//! What an agent's first message states of its subject, with the fields
//! of the issue it names that its mode's instructions take.
use anyhow::Result;

use crate::{
    forge::{
        ci::{
            JobState,
            run_action::Run,
            run_view::{RunJob, RunView},
        },
        items::{issue::IssueDetails, reference::ItemRef},
    },
    model::SpaceLinks,
};

#[derive(Debug, Clone, Default)]
pub struct Subject {
    /// The subject as the first message states it, the same in every mode.
    pub text: String,
    /// The issue it names, for the `{issue.*}` fields.
    pub(crate) issue: Option<IssueFields>,
}

impl Subject {
    pub fn told(text: String) -> Self {
        Self { text, issue: None }
    }

    /// `issue` as an agent's subject, worded the same in every mode; the
    /// body is the issue's description when the agent starts.
    pub fn issue(issue: &IssueDetails) -> Self {
        let number = issue.number.get();
        let mut text = format!("Issue #{number}: {}\n{}\n", issue.title, issue.url);
        let details = issue.details.trim();
        if !details.is_empty() {
            text.push_str(&format!("\nIssue description:\n{details}\n"));
        }
        text.push_str(&format!(
            "\n{}`shoal view` shows the issue with its comments and later edits.",
            comment_count(issue.comments)
        ));
        Self {
            text,
            issue: Some(IssueFields {
                number,
                title: issue.title.clone(),
                url: issue.url.to_string(),
            }),
        }
    }

    /// The CI run `run` names, read as `view`, as an agent's subject: its
    /// title, URL, commit and state, and its failed jobs, whose logs
    /// `shoal view ci` shows.
    pub fn run(run: &ItemRef, view: &RunView) -> Result<Self> {
        let read = &view.run;
        let mut text = format!("CI run: {}\n{run}\n", read.title(run.run()?));
        if let Some(commit) = &read.commit {
            text.push_str(&format!("Commit: {commit}\n"));
        }
        text.push_str(&run_state(read));
        let failed = failed_jobs(&view.jobs);
        if !failed.is_empty() {
            text.push_str(&format!("Failed jobs: {}\n", failed.join(", ")));
        }
        text.push_str(&format!(
            "\n`shoal view ci {run}` shows its jobs with the logs of the failed ones."
        ));
        Ok(Self::told(text))
    }
}

/// The line of a run's subject that states `run`'s state, with the result
/// it finished with once it finished.
fn run_state(run: &Run) -> String {
    match run.result {
        Some(result) if !run.state.unfinished() => format!("State: {} ({result})\n", run.state),
        _ => format!("State: {}\n", run.state),
    }
}

fn failed_jobs(jobs: &[RunJob]) -> Vec<&str> {
    (jobs.iter())
        .filter(|job| job.state == JobState::Failed)
        .map(|job| job.name.as_str())
        .collect()
}

/// What an agent's first message says of how many `comments` the issue
/// has, where the forge says: Shoal reports only those posted later.
fn comment_count(comments: Option<u64>) -> String {
    match comments {
        Some(0) => "The issue has no comments. ".to_owned(),
        Some(1) => "The issue has 1 comment. ".to_owned(),
        Some(count) => format!("The issue has {count} comments. "),
        None => String::new(),
    }
}

#[derive(Debug, Clone)]
pub(crate) struct IssueFields {
    pub(crate) number: u64,
    pub(crate) title: String,
    pub(crate) url: String,
}

impl IssueFields {
    /// The fields of the issue `links` assign, for an agent restored
    /// without its subject.
    pub(crate) fn linked(links: &SpaceLinks) -> Option<Self> {
        let issue = links.issue()?;
        Some(Self::at(&issue.url, issue.title.clone()))
    }

    /// The fields of `issue`, titled `title`, without asking the forge.
    pub(crate) fn at(issue: &ItemRef, title: Option<String>) -> Self {
        Self {
            number: issue.number().get(),
            title: title.unwrap_or_default(),
            url: issue.to_string(),
        }
    }
}

#[cfg(test)]
mod tests;
