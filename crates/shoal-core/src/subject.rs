use anyhow::{Result, bail};

use crate::{
    forge::{
        activity::view::ItemView,
        ci::{
            JobState,
            run_action::Run,
            run_view::{RunJob, RunView},
        },
        items::{link::ItemKind, reference::ItemRef},
    },
    model::SpaceLinks,
};

use self::fit::{ITEM_BYTES, LeftOut};

mod fit;

#[derive(Debug, Clone, Default)]
pub struct Subject {
    pub text: String,
    pub prompt: Option<String>,
    pub(crate) issue: Option<IssueFields>,
}

impl Subject {
    pub fn for_start(item: Option<Self>, prompt: Option<String>) -> Option<Self> {
        match prompt {
            Some(prompt) => Some(Self {
                prompt: Some(prompt),
                ..item.unwrap_or_default()
            }),
            None => item,
        }
    }

    pub(crate) fn first_message(&self, instructions: &str) -> String {
        [
            self.text.trim_end(),
            self.prompt.as_deref().unwrap_or_default(),
            instructions.trim_end(),
        ]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
    }

    pub fn told(text: String) -> Self {
        Self {
            text,
            ..Self::default()
        }
    }

    pub fn item(view: &ItemView) -> Result<Self> {
        let Some(details) = &view.details else {
            bail!("could not read {}: {}", view.url, view.errors.join("; "));
        };
        let (mut text, left_out) = fit::fitted(view, ITEM_BYTES);
        text.push('\n');
        text.push_str(&item_ending(view, left_out));
        let issue = (view.kind == ItemKind::Issue).then(|| IssueFields {
            number: details.number,
            title: details.title.clone(),
            url: view.url.to_string(),
        });
        Ok(Self {
            text,
            issue,
            prompt: None,
        })
    }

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
            "\n`shoal view {run}` shows its jobs with the logs of the failed ones."
        ));
        Ok(Self::told(text))
    }
}

fn item_ending(view: &ItemView, left_out: LeftOut) -> String {
    let kind = view.kind.noun();
    let reports = "Shoal reports each later comment, edit, review and CI result.";
    let held = match left_out {
        LeftOut::Nothing if view.errors.is_empty() => {
            return format!(
                "This is the whole {kind} as it is now, so it needs no `shoal view`: {reports}"
            );
        }
        LeftOut::Nothing => format!("This is the {kind} as it is now"),
        LeftOut::OldestComments(1) => {
            format!("This is the {kind} as it is now without its oldest comment")
        }
        LeftOut::OldestComments(count) => {
            format!("This is the {kind} as it is now without its {count} oldest comments")
        }
        LeftOut::Rest { comments } => {
            let comments = match comments {
                0 => String::new(),
                1 => "it leaves out its comment and ".into(),
                count => format!("it leaves out its {count} comments and "),
            };
            format!(
                "This {kind} is longer than a first message holds, so {comments}its text \
                 stops here"
            )
        }
    };
    let failed = match view.errors.is_empty() {
        true => "",
        false => ", and it lacks what the failed lookups above name",
    };
    format!(
        "{held}{failed}: `shoal view {}` shows the rest. {reports}",
        view.url
    )
}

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

#[derive(Debug, Clone)]
pub(crate) struct IssueFields {
    pub(crate) number: u64,
    pub(crate) title: String,
    pub(crate) url: String,
}

impl IssueFields {
    pub(crate) fn linked(links: &SpaceLinks) -> Option<Self> {
        let issue = links.issue()?;
        Some(Self::at(&issue.url, issue.title.clone()))
    }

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
