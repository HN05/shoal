//! What a tool call's input asks its tool for, told by the input's
//! fields, so that every agent tool's calls read alike.
use agent_sessions::Body;
use serde_json::Value;

use crate::views::thread::plan::StepState;

/// What a call's input asks its tool for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Shape {
    Looks(Looks),
    Acts(Acts),
}

/// A call that only looks at things.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Looks {
    Read(String),
    Search {
        pattern: String,
        place: Option<String>,
    },
}

/// A call that does something, or that no shape fits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Acts {
    Command(String),
    Edit {
        path: String,
        removed: String,
        added: String,
    },
    Write {
        path: String,
        content: String,
    },
    Patch(String),
    Fetch(String),
    Plan(Vec<(String, StepState)>),
    Agent(String),
    Other(String),
}

impl Shape {
    pub(super) fn of(input: &Body) -> Self {
        match input {
            Body::Inline { value } => Self::of_value(value),
            Body::Preview { head, .. } | Body::File { head, .. } => {
                Self::Acts(Acts::Other(first_line(head)))
            }
        }
    }

    fn of_value(input: &Value) -> Self {
        let text = |names: &[&str]| {
            (names.iter())
                .find_map(|name| input.get(name).and_then(Value::as_str))
                .map(str::to_owned)
        };
        let path = || text(&["file_path", "path", "notebook_path"]);
        let patch = input
            .as_str()
            .map(str::to_owned)
            .or_else(|| text(&["patch"]));
        if let Some(patch) = patch {
            return Self::Acts(Acts::Patch(patch));
        }
        if let Some(command) = command(input) {
            return Self::Acts(Acts::Command(command));
        }
        if let (Some(path), Some(added)) = (path(), text(&["new_string"])) {
            let removed = text(&["old_string"]).unwrap_or_default();
            return Self::Acts(Acts::Edit {
                path,
                removed,
                added,
            });
        }
        if let (Some(path), Some(content)) = (path(), text(&["content"])) {
            return Self::Acts(Acts::Write { path, content });
        }
        if let Some(steps) = plan_steps(input) {
            return Self::Acts(Acts::Plan(steps));
        }
        if let Some(pattern) = text(&["pattern", "query"]) {
            let place = path().or_else(|| text(&["glob"]));
            return Self::Looks(Looks::Search { pattern, place });
        }
        if let Some(url) = text(&["url"]) {
            return Self::Acts(Acts::Fetch(url));
        }
        if let (Some(description), Some(_)) = (text(&["description"]), text(&["prompt"])) {
            return Self::Acts(Acts::Agent(description));
        }
        if let Some(path) = path() {
            return Self::Looks(Looks::Read(path));
        }
        Self::Acts(Acts::Other(summary(input)))
    }
}

/// The command `input` runs: its text, or its arguments, of which a shell
/// started to run one command line gives that line.
fn command(input: &Value) -> Option<String> {
    let command = input.get("command").or_else(|| input.get("cmd"))?;
    if let Some(line) = command.as_str() {
        return Some(line.to_owned());
    }
    let arguments: Vec<&str> = command
        .as_array()?
        .iter()
        .filter_map(Value::as_str)
        .collect();
    match arguments.as_slice() {
        [_shell, flag, line] if flag.starts_with('-') && flag.contains('c') => {
            Some((*line).to_owned())
        }
        arguments => Some(arguments.join(" ")),
    }
}

/// The steps of the plan `input` sets, each with how far it is.
fn plan_steps(input: &Value) -> Option<Vec<(String, StepState)>> {
    let steps = input
        .get("todos")
        .or_else(|| input.get("plan"))?
        .as_array()?;
    let step = |step: &Value| {
        let name = step.get("content").or_else(|| step.get("step"))?.as_str()?;
        let state = match step.get("status").and_then(Value::as_str) {
            Some("completed") => StepState::Done,
            Some("in_progress") => StepState::Current,
            _ => StepState::Pending,
        };
        Some((name.to_owned(), state))
    };
    steps.iter().map(step).collect()
}

/// An input no shape fits, as its first text or else its JSON.
fn summary(input: &Value) -> String {
    let texts = input
        .as_object()
        .into_iter()
        .flat_map(|fields| fields.values());
    match texts.filter_map(Value::as_str).next() {
        Some(text) => first_line(text),
        None if input.is_null() => String::new(),
        None => input.to_string(),
    }
}

fn first_line(text: &str) -> String {
    text.lines().next().unwrap_or_default().to_owned()
}
