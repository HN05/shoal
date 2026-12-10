//! The conversation `shoal attach` shows of an agent served over ACP, as
//! plain text: the messages, the agent's thinking, its tool calls with
//! their results, and its errors.
use agent_sessions::{Body, Event, EventKind};
use shoal_client::transcripts::events::FollowedEvents;
use shoal_protocol::transcripts::FollowedSession;
use shoal_workers::attach::Shown;

use crate::cli::output::{Palette, Style};

/// The most lines of a tool call's input or result it shows.
const BODY_LINES: usize = 6;

/// A message's lines, which it shows all of.
const ALL: usize = usize::MAX;

/// The text that shows `shown`, a line each, with `palette`'s styles.
pub(super) fn render(shown: &Shown<'_>, palette: Palette) -> Vec<String> {
    match shown {
        Shown::Followed(FollowedEvents::Session(session)) => started(session, palette),
        Shown::Followed(FollowedEvents::Events(events)) => (events.events.iter())
            .flat_map(|event| event_lines(event, palette))
            .collect(),
        Shown::Sent => vec![palette.paint(Style::Muted, "Sent to the agent.")],
    }
}

/// The lines that open `session`'s conversation, with how to use it.
fn started(session: &FollowedSession, palette: Palette) -> Vec<String> {
    let reported = &session.session;
    vec![
        palette.paint(
            Style::Heading,
            format!("{} session {}", reported.agent, reported.session),
        ),
        palette.paint(
            Style::Muted,
            "Type a message and press Enter to send it to the agent. Press Ctrl-D to detach.",
        ),
    ]
}

/// The lines of `event`; none for one the conversation leaves out, such as
/// usage.
fn event_lines(event: &Event, palette: Palette) -> Vec<String> {
    let (label, style, text, most) = match &event.kind {
        EventKind::UserMessage { text } => {
            ("Prompt".to_owned(), Style::Attention, text.clone(), ALL)
        }
        EventKind::AssistantText { text } => {
            ("Agent".to_owned(), Style::Heading, text.clone(), ALL)
        }
        EventKind::Thinking { text } if !text.is_empty() => {
            ("Thinking".to_owned(), Style::Muted, text.clone(), ALL)
        }
        EventKind::ToolCall { name, input, .. } => (
            format!("Tool {name}"),
            Style::Active,
            body_text(input),
            BODY_LINES,
        ),
        EventKind::ToolResult {
            output, is_error, ..
        } => {
            let (label, style) = match is_error {
                true => ("Failed", Style::Error),
                false => ("Result", Style::Muted),
            };
            (label.to_owned(), style, body_text(output), BODY_LINES)
        }
        EventKind::Subagent { id, name, .. } => (
            "Subagent".to_owned(),
            Style::Active,
            name.clone().unwrap_or_else(|| id.clone()),
            ALL,
        ),
        EventKind::Error { message } => ("Error".to_owned(), Style::Error, message.clone(), ALL),
        EventKind::Thinking { .. }
        | EventKind::Usage(_)
        | EventKind::Other { .. }
        | EventKind::Unreadable { .. } => return Vec::new(),
    };
    let label = palette.paint(style, format!("{label}:"));
    labelled(&label, &text, most)
}

/// `text` after `label`, its later lines indented, at most `most` of them,
/// then how many more it has.
fn labelled(label: &str, text: &str, most: usize) -> Vec<String> {
    let mut lines = text.trim_end().lines();
    let first = match lines.next() {
        Some(first) if !first.is_empty() => format!("{label} {first}"),
        _ => label.to_owned(),
    };
    let rest: Vec<&str> = lines.collect();
    let shown = rest.len().min(most.saturating_sub(1));
    let more = rest.len() - shown;
    let indented = rest[..shown].iter().map(|line| format!("  {line}"));
    let more = (more > 0).then(|| format!("  … {more} more lines"));
    std::iter::once(first).chain(indented).chain(more).collect()
}

/// The text of a call's input or a result's output: a string's text, other
/// JSON as written, or the first lines of a large one.
fn body_text(body: &Body) -> String {
    match body {
        Body::Inline {
            value: serde_json::Value::String(text),
        } => text.clone(),
        Body::Inline {
            value: serde_json::Value::Null,
        } => String::new(),
        Body::Inline { value } => value.to_string(),
        Body::Preview { head, .. } | Body::File { head, .. } => format!("{head}\n…"),
    }
}

#[cfg(test)]
mod tests;
