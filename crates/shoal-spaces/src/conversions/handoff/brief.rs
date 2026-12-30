use shoal_protocol::space_names::SpaceName;

use super::{Leaving, copies::Listed};
use crate::{
    agent::Agent, config::modes::ModeName, execution::recovery::HandoffBrief, model::Space,
};

pub fn told(space: &Space, leaving: Option<&Leaving>, taking: &Agent, listed: &[Listed]) -> String {
    let mut parts = vec![taken_over(space, leaving, taking)];
    if !listed.is_empty() {
        parts.push(sessions(space, leaving, listed));
    }
    parts.join("\n\n")
}

/// The agent's session went on under the instructions of the mode it `left`,
/// which its fork still reads.
pub fn changed_mode(space: &SpaceName, left: &ModeName, mode: &ModeName) -> String {
    format!(
        "Shoal converted this space, {space}, from the {left} mode to the {mode} mode. The instructions of the {mode} mode replace those of the {left} mode."
    )
}

/// `next` for an agent that leaves before it was told `earlier`. Its notes
/// stand, and what it was told does too where the same agent `goes_on`; one
/// that takes over is told of every session anew.
pub fn after(earlier: HandoffBrief, next: HandoffBrief, goes_on: bool) -> HandoffBrief {
    let joined = |parts: Vec<String>| (!parts.is_empty()).then(|| parts.join("\n\n"));
    HandoffBrief {
        told: match goes_on {
            true => format!("{}\n\n{}", earlier.told, next.told),
            false => next.told,
        },
        note: joined(earlier.note.into_iter().chain(next.note).collect()),
    }
}

fn taken_over(space: &Space, leaving: Option<&Leaving>, taking: &Agent) -> String {
    let from = match leaving {
        Some(leaving) => format!(" that {} started", leaving.agent),
        None => String::new(),
    };
    let work = match space.links.issue() {
        Some(issue) => match &issue.title {
            Some(title) => format!(" It works on the issue \"{title}\", {}.", issue.url),
            None => format!(" It works on the issue {}.", issue.url),
        },
        None => String::new(),
    };
    format!(
        "Shoal handed the work of this space, {}, over to you, {taking}: you continue work{from} in another agent tool.{work}",
        space.name
    )
}

fn sessions(space: &Space, leaving: Option<&Leaving>, listed: &[Listed]) -> String {
    let stale = match space.worktree() {
        Some(_) => "the worktree",
        None => "the files",
    };
    let mut text = format!(
        "The earlier sessions are copied into this space's attached files as each tool wrote them, oldest first; what the tools printed in them may be stale against {stale} now."
    );
    let first = leaving.and_then(|leaving| leaving.session.as_ref());
    for session in listed {
        text.push_str("\n- ");
        text.push_str(&line(session, first == Some(&session.session)));
    }
    text
}

fn line(session: &Listed, first: bool) -> String {
    let mark = match first {
        true => " (the one just stopped: read it first)",
        false => "",
    };
    let name = format!("{} session {}{mark}", session.agent, session.session);
    if let Some(missing) = &session.missing {
        return format!("{name}: not copied, {missing}");
    }
    let others = match session.others {
        0 => String::new(),
        1 => ", with 1 more file of it that shoal files lists".to_owned(),
        others => format!(", with {others} more files of it that shoal files lists"),
    };
    match &session.transcript {
        Some(transcript) => format!("{name}: {}{others}", transcript.display()),
        None => format!("{name}: no conversation file{others}"),
    }
}

#[cfg(test)]
mod tests;
