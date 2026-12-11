//! What a tool call of the agent's did, told by the shape of its input, so
//! that every agent tool's calls read alike.
mod details;
mod shape;

use shape::{Acts, Looks, Shape};

use super::plan::StepState;
use crate::transcript::{Call, CallResult};

/// Something the agent did with its tools.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Work {
    pub state: WorkState,
    /// What it did, such as `Ran` or `Explored`.
    pub verb: String,
    /// What it did it to, such as a command or a file; empty for a group.
    pub subject: String,
    /// What shows under it: a command's output, an edit's lines, or the
    /// steps of a group.
    pub details: Vec<Detail>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkState {
    Running,
    Done,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Detail {
    pub text: String,
    pub tone: DetailTone,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetailTone {
    Plain,
    /// Output, and what stands for lines left out.
    Muted,
    Added,
    Removed,
    /// A step of the agent's plan.
    Step(StepState),
}

impl Detail {
    fn new(text: impl Into<String>, tone: DetailTone) -> Self {
        Self {
            text: text.into(),
            tone,
        }
    }
}

/// How a session's calls show.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Showing<'a> {
    /// Whether the session went on past the calls, so that one without a
    /// result no longer runs.
    pub(crate) session_goes_on: bool,
    /// The directory the agent works in, which paths show relative to.
    pub(crate) directory: &'a str,
}

impl Showing<'_> {
    /// `path` as it shows: from the agent's directory when it lies in it.
    fn path(&self, path: &str) -> String {
        (path.strip_prefix(self.directory))
            .and_then(|below| below.strip_prefix('/'))
            .unwrap_or(path)
            .to_owned()
    }
}

/// The work items of `calls`, the calls between two things the agent or
/// the user said: calls that only look at things form one item.
pub(crate) fn of_calls(calls: &[&Call], showing: Showing<'_>) -> Vec<Work> {
    let mut works: Vec<Work> = Vec::new();
    let mut exploring: Vec<(&Call, Looks)> = Vec::new();
    for call in calls {
        match Shape::of(&call.input) {
            Shape::Looks(looks) => exploring.push((call, looks)),
            Shape::Acts(acts) => {
                works.extend(explored(std::mem::take(&mut exploring), showing));
                works.push(acted(call, acts, showing));
            }
        }
    }
    works.extend(explored(exploring, showing));
    works
}

/// The state of `call`: a call without a result runs, unless the session
/// went on without one.
fn state(call: &Call, session_goes_on: bool) -> WorkState {
    match &call.result {
        Some(CallResult { failed: true, .. }) => WorkState::Failed,
        Some(_) => WorkState::Done,
        None if session_goes_on => WorkState::Done,
        None => WorkState::Running,
    }
}

/// The item of a call that does something: what it did, to what, and
/// under it the change it made, or its output where it made none.
fn acted(call: &Call, acts: Acts, showing: Showing<'_>) -> Work {
    let state = state(call, showing.session_goes_on);
    let running = state == WorkState::Running;
    let (verb, subject, change) = match acts {
        Acts::Command(command) => (verb(running, "Running", "Ran"), command, None),
        Acts::Other(summary) => (call.name.clone(), summary, None),
        Acts::Edit {
            path,
            removed,
            added,
        } => {
            let counts = details::counts(details::lines(&added), details::lines(&removed));
            let subject = format!("{} {counts}", showing.path(&path));
            let change = details::edit(&removed, &added);
            (verb(running, "Editing", "Edited"), subject, Some(change))
        }
        Acts::Write { path, content } => {
            let counts = details::counts(details::lines(&content), 0);
            let subject = format!("{} {counts}", showing.path(&path));
            let change = details::written(&content);
            (verb(running, "Writing", "Wrote"), subject, Some(change))
        }
        Acts::Patch(patch) => {
            let (files, change) = (details::patch_files(&patch), details::patch(&patch));
            (verb(running, "Editing", "Edited"), files, Some(change))
        }
        Acts::Plan(steps) => {
            let steps = details::steps(steps);
            ("Updated the plan".to_owned(), String::new(), Some(steps))
        }
        Acts::Fetch(url) => (verb(running, "Fetching", "Fetched"), url, Some(Vec::new())),
        Acts::Agent(description) => {
            let verb = verb(running, "Running agent", "Ran agent");
            (verb, description, Some(Vec::new()))
        }
    };
    Work {
        state,
        verb,
        subject,
        details: under(call, state, change),
    }
}

/// What shows under a call's item: the `change` it made, with its output
/// once it failed, or its output where it tells no change.
fn under(call: &Call, state: WorkState, change: Option<Vec<Detail>>) -> Vec<Detail> {
    let output = || {
        call.result
            .as_ref()
            .map(details::output)
            .unwrap_or_default()
    };
    match change {
        None => output(),
        Some(mut change) => {
            if state == WorkState::Failed {
                change.extend(output());
            }
            change
        }
    }
}

fn verb(running: bool, while_running: &str, done: &str) -> String {
    match running {
        true => while_running.to_owned(),
        false => done.to_owned(),
    }
}

/// The item of the calls that only looked at things: one line per search,
/// and one for the files read in a row.
fn explored(calls: Vec<(&Call, Looks)>, showing: Showing<'_>) -> Option<Work> {
    if calls.is_empty() {
        return None;
    }
    let states = (calls.iter()).map(|(call, _)| state(call, showing.session_goes_on));
    let state = state_of_all(states.collect());
    Some(Work {
        state,
        verb: verb(state == WorkState::Running, "Exploring", "Explored"),
        subject: String::new(),
        details: looked(calls.into_iter().map(|(_, looks)| looks), showing),
    })
}

/// The state of an item of several calls: it runs while one does, and
/// failed only when all did.
fn state_of_all(states: Vec<WorkState>) -> WorkState {
    if states.contains(&WorkState::Running) {
        WorkState::Running
    } else if states.iter().all(|state| *state == WorkState::Failed) {
        WorkState::Failed
    } else {
        WorkState::Done
    }
}

/// What the calls looked at: a line per search, and one for the files
/// read in a row.
fn looked(looks: impl Iterator<Item = Looks>, showing: Showing<'_>) -> Vec<Detail> {
    let mut details: Vec<Detail> = Vec::new();
    let mut reading = false;
    for looks in looks {
        match looks {
            Looks::Read(path) => {
                let name = file_name(&path);
                match details.last_mut().filter(|_| reading) {
                    Some(last) => last.text = format!("{}, {name}", last.text),
                    None => details.push(Detail::new(format!("Read {name}"), DetailTone::Plain)),
                }
                reading = true;
            }
            Looks::Search { pattern, place } => {
                let text = match place {
                    Some(place) => format!("Search {pattern} in {}", showing.path(&place)),
                    None => format!("Search {pattern}"),
                };
                details.push(Detail::new(text, DetailTone::Plain));
                reading = false;
            }
        }
    }
    details
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

#[cfg(test)]
mod tests;
