//! The timeline: what the user, the space's agent and Shoal said in the
//! space's threads and messages, oldest first.
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    alerts::Sender,
    threads::{Post, Thread},
    time::UnixTime,
};

use crate::{Model, time::ago};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimelineItem {
    /// What tells it apart from the other items, as a list's key.
    pub key: String,
    pub author: Author,
    pub text: String,
    /// How long ago it was said, such as `5m`.
    pub time: String,
    /// The thread it was said in, such as `3.1 Retry the fetch`; none for a
    /// message to the agent.
    pub context: Option<String>,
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
    let mut said: Vec<(UnixTime, TimelineItem)> = Vec::new();
    for thread in model
        .replica
        .threads()
        .filter(|thread| involves(thread, space))
    {
        said.extend(
            (thread.posts.iter()).map(|post| (post.created_at, post_item(model, thread, post))),
        );
    }
    let messages = (model.replica.alerts()).filter(|alert| {
        alert.sender == Sender::User && alert.recipient.as_ref().is_some_and(|to| to.id == *space)
    });
    for alert in messages {
        let item = TimelineItem {
            key: format!("alert:{}", alert.seq),
            author: Author::User,
            text: alert.message.clone(),
            time: ago(alert.created_at, model.now),
            context: None,
            pending: false,
        };
        said.push((alert.created_at, item));
    }
    said.sort_by_key(|(at, _)| *at);
    let mut items: Vec<_> = said.into_iter().map(|(_, item)| item).collect();
    items.extend(pending_items(model, space));
    items
}

/// Whether `space` opened, holds or numbers `thread`.
fn involves(thread: &Thread, space: &SpaceId) -> bool {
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
        author,
        text: post.post.text.clone(),
        time: ago(post.created_at, model.now),
        context: Some(format!(
            "{} {}",
            super::requests::shown_number(thread.number),
            thread.name
        )),
        pending: false,
    }
}

/// The messages to `space`'s agent and the answers in its threads that the
/// daemon has yet to confirm.
fn pending_items(model: &Model, space: &SpaceId) -> Vec<TimelineItem> {
    let messages = (model.writes.messages_to(space)).map(|(pending, text)| (pending, text, None));
    let answers = (model.replica.threads())
        .filter(|thread| involves(thread, space))
        .flat_map(|thread| {
            let context = format!(
                "{} {}",
                super::requests::shown_number(thread.number),
                thread.name
            );
            (model.writes.answers_in(thread.number))
                .map(move |(pending, text)| (pending, text, Some(context.clone())))
        });
    let mut pending: Vec<_> = messages.chain(answers).collect();
    pending.sort_by_key(|(pending, ..)| pending.id);
    (pending.into_iter())
        .map(|(pending, text, context)| TimelineItem {
            key: format!("pending:{:?}", pending.id),
            author: Author::User,
            text: text.to_owned(),
            time: ago(pending.issued_at, model.now),
            context,
            pending: true,
        })
        .collect()
}
