//! What an entity shows of its state, as named facts in words, without what
//! changes all the time and means nothing by itself.
use std::collections::{BTreeMap, BTreeSet};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_protocol::list_status::ListStatus;
use shoal_protocol::sections::{Content, Lease, Leases, StepBlocker, Summary};
use shoal_protocol::status_lines::{Blocking, Checks, Line, Party, PrState, SpaceLine};
use shoal_protocol::view_rows::Field;
use shoal_selectors::{LeaseField, Value};

const IN_PROGRESS: &str = "in progress";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct Facts(BTreeMap<String, String>);

/// A fact that differs between two reads; none where the entity had or has
/// no such fact.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct FactChange {
    pub fact: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
}

impl Facts {
    #[cfg(test)]
    pub(crate) fn from_pairs(pairs: &[(String, String)]) -> Self {
        Self(pairs.iter().cloned().collect())
    }

    /// Every fact that differs in `now`, by name.
    pub fn changes(&self, now: &Self) -> Vec<FactChange> {
        let names: BTreeSet<&String> = self.0.keys().chain(now.0.keys()).collect();
        (names.into_iter())
            .map(|name| FactChange {
                fact: name.clone(),
                from: self.0.get(name).cloned(),
                to: now.0.get(name).cloned(),
            })
            .filter(|change| change.from != change.to)
            .collect()
    }

    /// What to show of it where nothing tells what changed.
    pub fn summary(&self) -> String {
        let facts: Vec<String> = (self.0.iter())
            .map(|(name, value)| format!("{name} {value}"))
            .collect();
        facts.join(", ")
    }

    fn set(&mut self, name: impl Into<String>, value: impl Into<String>) {
        self.0.insert(name.into(), value.into());
    }

    fn set_some(&mut self, name: &str, value: Option<impl ToString>) {
        if let Some(value) = value {
            self.set(name, value.to_string());
        }
    }

    fn flag(&mut self, name: &str, holds: bool) {
        self.set(name, if holds { "yes" } else { "no" });
    }

    /// The facts of an entity named whole; none for one that could not be
    /// read.
    pub fn of_line(line: &Line) -> Option<Self> {
        let mut facts = Self::default();
        match line {
            Line::Space(space) => facts.space(space),
            Line::Task(task) => facts.set("state", settled(task.status)),
            Line::Machine(machine) => {
                facts.set("name", &machine.name);
                facts.set_some("state", line.state());
                facts.flag("paused", machine.paused);
            }
            Line::Repository(repository) => facts.set("name", &repository.name),
            Line::Issue(issue) => {
                facts.set("title", &issue.title);
                facts.set_some("state", line.state());
            }
            Line::Pr(pr) => {
                facts.set("title", &pr.title);
                if !facts.pr(&pr.state, line.state()) {
                    return None;
                }
            }
            Line::Ci(run) => {
                facts.set_some("workflow", run.workflow.as_ref());
                facts.set("state", run.state.as_str());
                facts.names("failed jobs", &run.failed_jobs);
            }
            Line::Thread(thread) => {
                facts.set("name", &thread.name);
                facts.set_some("state", line.state());
                facts.set_some("waits for", thread.waiting_on.as_ref().map(party));
            }
            Line::Post(post) => facts.set("text", &post.text),
            Line::Alert(_) => facts.set_some("state", line.state()),
            Line::Approval(approval) => {
                facts.set("name", &approval.name);
                facts.set_some("state", line.state());
            }
            Line::Review(review) => facts.set("state", &review.status),
            Line::Unread { .. } => return None,
        }
        Some(facts)
    }

    /// Those of a space whose turns watches start, without how a turn left
    /// it.
    pub fn without_turns(mut self) -> Self {
        let of_turns = [
            ListStatus::NeedsInput.label(),
            ListStatus::Ready.label(),
            ListStatus::Failed.label(),
        ];
        if (self.0.get("state")).is_some_and(|state| of_turns.contains(&state.as_str())) {
            self.set("state", IN_PROGRESS);
        }
        self
    }

    fn space(&mut self, space: &SpaceLine) {
        self.set("name", space.name.to_string());
        self.set("state", settled(space.status));
        self.set_some("machine", space.machine);
        let prs: Vec<String> = (space.prs.iter())
            .map(|pr| pr.selector.to_string())
            .collect();
        self.names("prs", &prs);
        let blockers: Vec<String> = (space.blockers.iter())
            .map(|blocker| match blocker {
                Blocking::Entity { selector } => selector.to_string(),
                Blocking::Named { name } => name.clone(),
            })
            .collect();
        self.names("blockers", &blockers);
    }

    /// Whether `pr` holds all of its facts, which a failed lookup leaves
    /// out.
    fn pr(&mut self, pr: &PrState, state: Option<String>) -> bool {
        self.set_some("state", state);
        self.set_some("merge queue", pr.queue.map(|place| place.as_str()));
        self.set_some("checks", pr.checks.as_ref().map(checks));
        self.set_some("review", pr.review.map(|review| review.as_str()));
        self.flag("conflicts", pr.conflicts);
        pr.error.is_none()
    }

    fn names(&mut self, name: &str, names: &[String]) {
        if !names.is_empty() {
            self.set(name, names.join(", "));
        }
    }

    pub fn of_fields(fields: &[Field]) -> Self {
        let mut facts = Self::default();
        for field in fields {
            let value = field.value.as_ref().map(in_words);
            facts.set_some(&field.property.path(), value);
        }
        facts
    }

    /// The one fact of a path to a lease's value.
    pub fn of_lease_value(leases: &Leases, field: LeaseField) -> Self {
        let mut facts = Self::default();
        let value = leases.value(field).as_ref().map(in_words);
        facts.set_some(field.word(), value);
        facts
    }

    /// The facts of a section. One whose entries have names gives a fact to
    /// each, and one that changes all the time only its summary.
    pub fn of_content(content: &Content) -> Self {
        let mut facts = Self::default();
        let section = content.section();
        match content {
            Content::Progress { progress } => {
                if let Some(progress) = progress {
                    facts.set_some("status", progress.status.as_ref());
                    for step in &progress.steps {
                        facts.set(
                            format!("step {}", step.name),
                            if step.done { "done" } else { "open" },
                        );
                    }
                }
            }
            Content::Blockers { blockers } => {
                for blocker in blockers {
                    facts.set(blocker_name(blocker), &blocker.blocker.reason);
                }
            }
            Content::Files { files } => {
                for file in files {
                    facts.set(format!("file {}", file.name), "attached");
                }
            }
            Content::Checkpoints { checkpoints } => {
                for checkpoint in checkpoints {
                    facts.set(format!("checkpoint {}", checkpoint.number), "kept");
                }
            }
            Content::Jobs { jobs } => {
                for job in jobs {
                    facts.set(format!("job {}", job.name), job.state.as_str());
                }
            }
            Content::Conflicts { check } => {
                if let Some(check) = check {
                    facts.names("conflicting files", &check.files);
                    facts.names("changed on both sides", &check.changed_on_both_sides);
                }
            }
            Content::Leases(leases) => {
                for lease in leases.each() {
                    facts.set(lease.path(), standing(lease));
                }
            }
            Content::MachineLeases(leases) => {
                for space in &leases.spaces {
                    for lease in space.leases.each() {
                        facts.set(format!("{}/{}", space.space, lease.path()), standing(lease));
                    }
                }
            }
            // A page holds only the newest requests, so one that slides off
            // it is no change.
            Content::History { requests } => {
                let newest = (requests.first())
                    .map(|entry| format!("#{} {}", entry.id, entry.request.status));
                facts.set_some("newest request", newest);
            }
            // No watch follows it.
            Content::Catalog(_) => {}
            Content::Log { .. }
            | Content::Edits { .. }
            | Content::AlertFiles { .. }
            | Content::Sessions(_)
            | Content::Usage(_)
            | Content::Permissions { .. }
            | Content::Cleanup(_)
            | Content::Diff(_)
            | Content::ThreadDiff { .. }
            | Content::Code { .. }
            | Content::Config { .. }
            | Content::MachineUsage(_)
            | Content::Queue { .. }
            | Content::Branches { .. }
            | Content::Commits(_)
            | Content::RunLog { .. }
            | Content::RunUsage { .. } => match content.summary() {
                Some(Summary::Count { count, .. }) => {
                    facts.set(section.word(), count.to_string());
                }
                Some(Summary::Text { text }) => facts.set(section.word(), text),
                Some(Summary::Latest { .. } | Summary::Unread { .. }) | None => {}
            },
        }
        facts
    }
}

fn in_words(value: &Value) -> String {
    match value {
        Value::Text(text) => text.clone(),
        value => value.to_string(),
    }
}

fn standing(lease: Lease<'_>) -> String {
    match lease {
        Lease::Request(asked) => asked.status.to_string(),
        Lease::Port(_) | Lease::Simulator(_) | Lease::Containers(_) | Lease::Resource(_) => {
            "held".to_owned()
        }
    }
}

/// A status without the turns of an agent that goes on with its work,
/// which each message it reads would change.
fn settled(status: ListStatus) -> &'static str {
    match status {
        ListStatus::NeedsInput
        | ListStatus::Ready
        | ListStatus::Failed
        | ListStatus::Removing
        | ListStatus::Moving
        | ListStatus::Finished => status.label(),
        ListStatus::Blocked | ListStatus::PreparationBlocked => ListStatus::Blocked.label(),
        ListStatus::Working
        | ListStatus::ProcessRunning
        | ListStatus::ParentWorking
        | ListStatus::Stopped
        | ListStatus::Starting
        | ListStatus::Preparing
        | ListStatus::Restoring
        | ListStatus::Updating
        | ListStatus::Reconciling
        | ListStatus::Stopping
        | ListStatus::Queued
        | ListStatus::Waiting
        | ListStatus::Asleep
        | ListStatus::Inactive => IN_PROGRESS,
    }
}

/// Whether the log of a space tells of `change` itself, so that both would
/// say it twice.
pub fn logged(change: &FactChange) -> bool {
    let told = [
        ListStatus::Ready.label(),
        ListStatus::Blocked.label(),
        ListStatus::Finished.label(),
        ListStatus::Removing.label(),
        IN_PROGRESS,
    ];
    let logs =
        |state: &Option<String>| (state.as_deref()).is_none_or(|state| told.contains(&state));
    match change.fact.as_str() {
        "name" | "prs" | "blockers" => true,
        "state" => logs(&change.from) && logs(&change.to),
        _ => false,
    }
}

fn checks(checks: &Checks) -> String {
    match checks {
        Checks::Passed => "passed".to_owned(),
        Checks::Pending => "pending".to_owned(),
        Checks::Failed { names } => format!("failed ({})", names.join(", ")),
    }
}

fn party(party: &Party) -> String {
    match party {
        Party::User => "the user".to_owned(),
        Party::Shoal => "Shoal".to_owned(),
        Party::Space { selector } => selector.to_string(),
        Party::Unnumbered { name } => name.clone(),
    }
}

fn blocker_name(blocker: &StepBlocker) -> String {
    let cause = blocker.blocker.cause();
    match &blocker.step {
        Some(step) => format!("blocker {cause} on step {step}"),
        None => format!("blocker {cause}"),
    }
}

#[cfg(test)]
mod tests;
