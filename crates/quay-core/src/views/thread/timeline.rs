//! The timeline: what the user, the space's agent and Shoal said in the
//! space's threads and messages, and what the agent's session tells of its
//! work, oldest first.
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    alerts::Sender,
    item_numbers::ItemNumber,
    threads::{Post, Thread},
    time::UnixTime,
};

use super::work::{self, Showing, Work};
use crate::{
    Model,
    time::ago,
    transcript::{Call, Entry, EntryKind},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimelineItem {
    /// What tells it apart from the other items, as a list's key.
    pub key: String,
    /// How long ago it was said or done, such as `5m`; empty where the
    /// session states no time.
    pub time: String,
    pub content: Content,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Content {
    /// What someone said in one of the space's threads, or the user's
    /// message to its agent.
    Said(Said),
    /// What the agent was prompted with, from its session.
    Prompt(String),
    /// Text the agent wrote in its session, as markdown.
    Reply(String),
    Thinking(String),
    /// An error the agent tool met.
    Error(String),
    Work(Work),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Said {
    pub author: Author,
    pub text: String,
    /// The thread it was said in, such as `3.1 Retry the fetch`; none for a
    /// message to the agent.
    pub context: Option<String>,
    /// The thread it was said in.
    pub thread: Option<ItemNumber>,
    /// Whether the daemon has yet to confirm it.
    pub pending: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Author {
    User,
    /// A space's agent, by the space's name.
    Space(String),
    Shoal,
}

/// The items of `space`'s timeline: confirmed ones by time, then pending
/// ones in the order they were written.
pub(crate) fn items(model: &Model, space: &SpaceId) -> Vec<TimelineItem> {
    let mut timed = said(model, space);
    timed.extend(session_items(model, space));
    // The sort is stable, so a session's entries keep their order where
    // they state the same time.
    timed.sort_by_key(|(at, _)| *at);
    let mut items: Vec<_> = timed.into_iter().map(|(_, item)| item).collect();
    items.extend(pending_items(model, space));
    items
}

type Timed = (Option<UnixTime>, TimelineItem);

/// What was said in `space`'s threads and to its agent.
fn said(model: &Model, space: &SpaceId) -> Vec<Timed> {
    let posts = (model.replica.threads())
        .filter(|thread| involves(thread, space))
        .flat_map(|thread| {
            (thread.posts.iter())
                .map(|post| (Some(post.created_at), post_item(model, thread, post)))
        });
    let prompts = prompts(model, space);
    let messages = (model.replica.alerts())
        .filter(|alert| {
            alert.sender == Sender::User
                && alert.recipient.as_ref().is_some_and(|to| to.id == *space)
        })
        .filter(|alert| !prompted_with(&prompts, &alert.message, alert.created_at))
        .map(|alert| {
            let item = TimelineItem {
                key: format!("alert:{}", alert.seq),
                time: ago(alert.created_at, model.now),
                content: Content::Said(Said {
                    author: Author::User,
                    text: alert.message.clone(),
                    context: None,
                    thread: None,
                    pending: false,
                }),
            };
            (Some(alert.created_at), item)
        });
    posts.chain(messages).collect()
}

/// What the followed session of `space` shows its agent was prompted with,
/// each with when.
fn prompts<'a>(model: &'a Model, space: &SpaceId) -> Vec<(Option<UnixTime>, &'a str)> {
    let entries = (model.sessions.transcript_of(space))
        .into_iter()
        .flat_map(|transcript| transcript.entries());
    entries
        .filter_map(|entry| match &entry.kind {
            EntryKind::Prompt(text) => Some((entry.at, text.as_str())),
            _ => None,
        })
        .collect()
}

/// Whether one of `prompts` carries `message`, sent at `sent`: the session
/// then shows the message itself, as the agent read it.
fn prompted_with(prompts: &[(Option<UnixTime>, &str)], message: &str, sent: UnixTime) -> bool {
    let message = message.trim();
    (prompts.iter()).any(|(at, prompt)| {
        at.is_none_or(|at| at >= sent) && !message.is_empty() && prompt.contains(message)
    })
}

/// Whether `space` opened, holds or numbers `thread`.
pub(super) fn involves(thread: &Thread, space: &SpaceId) -> bool {
    let holds = thread
        .holder
        .space()
        .is_some_and(|holder| holder.id == *space);
    let opened = (thread.opener_space.as_ref()).is_some_and(|opener| opener.id == *space);
    thread.space_id == *space || holds || opened
}

fn post_item(model: &Model, thread: &Thread, post: &Post) -> TimelineItem {
    let author = match post.sender {
        Sender::User => Author::User,
        Sender::Shoal => Author::Shoal,
        Sender::Space => {
            let name = (post.space.as_ref()).and_then(|space| space.name.as_ref());
            Author::Space(name.unwrap_or(&thread.space).to_string())
        }
    };
    TimelineItem {
        key: format!("post:{}", post.id),
        time: ago(post.created_at, model.now),
        content: Content::Said(Said {
            author,
            text: post.post.text.clone(),
            context: Some(thread_context(thread)),
            thread: Some(thread.number),
            pending: false,
        }),
    }
}

fn thread_context(thread: &Thread) -> String {
    format!(
        "{} {}",
        super::requests::shown_number(thread.number),
        thread.name
    )
}

/// What the followed session of `space` tells: each thing said, and
/// between them the agent's tool calls as work items.
fn session_items(model: &Model, space: &SpaceId) -> Vec<Timed> {
    let Some(transcript) = model.sessions.transcript_of(space) else {
        return Vec::new();
    };
    let directory = (model.replica.space(space))
        .map(|record| record.space.workdir.path().to_string_lossy().into_owned())
        .unwrap_or_default();
    let entries: Vec<&Entry> = transcript.entries().collect();
    let mut items = Vec::new();
    let mut calls: Vec<(&Entry, &Call)> = Vec::new();
    for (index, entry) in entries.iter().enumerate() {
        let content = match &entry.kind {
            EntryKind::Call(call) => {
                calls.push((entry, call));
                continue;
            }
            EntryKind::Prompt(text) => Content::Prompt(text.clone()),
            EntryKind::Reply(text) => Content::Reply(text.clone()),
            EntryKind::Thinking(text) => Content::Thinking(text.clone()),
            EntryKind::Error(message) => Content::Error(message.clone()),
        };
        // A prompt after a call without a result means the tool never
        // answered, as when the user interrupted it.
        let goes_on = entries[index..]
            .iter()
            .any(|later| matches!(later.kind, EntryKind::Prompt(_)));
        let showing = Showing {
            session_goes_on: goes_on,
            directory: &directory,
        };
        items.extend(work_items(model, std::mem::take(&mut calls), showing));
        items.push((entry.at, session_item(model, entry, content)));
    }
    let showing = Showing {
        session_goes_on: false,
        directory: &directory,
    };
    items.extend(work_items(model, calls, showing));
    items
}

fn work_items(model: &Model, calls: Vec<(&Entry, &Call)>, showing: Showing<'_>) -> Vec<Timed> {
    let Some((first, _)) = calls.first() else {
        return Vec::new();
    };
    let only_calls: Vec<&Call> = calls.iter().map(|(_, call)| *call).collect();
    (work::of_calls(&only_calls, showing).into_iter().enumerate())
        .map(|(index, work)| {
            let mut item = session_item(model, first, Content::Work(work));
            item.key = format!("{}:work{index}", first.key);
            (first.at, item)
        })
        .collect()
}

fn session_item(model: &Model, entry: &Entry, content: Content) -> TimelineItem {
    TimelineItem {
        key: entry.key.clone(),
        time: (entry.at).map_or_else(String::new, |at| ago(at, model.now)),
        content,
    }
}

/// The messages to `space`'s agent and the answers in its threads that the
/// daemon has yet to confirm.
fn pending_items(model: &Model, space: &SpaceId) -> Vec<TimelineItem> {
    let messages = (model.writes.messages_to(space)).map(|(pending, text)| (pending, text, None));
    let answers = (model.replica.threads())
        .filter(|thread| involves(thread, space))
        .flat_map(|thread| {
            (model.writes.answers_in(thread.number))
                .map(move |(pending, text)| (pending, text, Some(thread)))
        });
    let mut pending: Vec<_> = messages.chain(answers).collect();
    pending.sort_by_key(|(pending, ..)| pending.id);
    (pending.into_iter())
        .map(|(pending, text, thread)| TimelineItem {
            key: format!("pending:{:?}", pending.id),
            time: ago(pending.issued_at, model.now),
            content: Content::Said(Said {
                author: Author::User,
                text: text.to_owned(),
                context: thread.map(thread_context),
                thread: thread.map(|thread| thread.number),
                pending: true,
            }),
        })
        .collect()
}
