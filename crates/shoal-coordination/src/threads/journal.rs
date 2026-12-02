//! The journal events of threads, which the writers of a thread's rows
//! record as they open, release, post in and resolve it. A thread that
//! holds its posts, as a pending review's does, records none until it
//! releases them.
use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::events::{SpaceEvent, ThreadEvent};
use shoal_protocol::threads::{Outcome, Sender, Thread, ThreadSpace};
use shoal_store::Write;

use crate::item_numbers::ItemNumber;

/// A thread as its events name it: the space it is numbered in, its
/// number while that space has one, and its name.
pub(super) struct Subject {
    pub(super) space_id: SpaceId,
    pub(super) number: Option<ItemNumber>,
    pub(super) name: String,
}

impl Subject {
    pub(super) fn of(thread: &Thread) -> Self {
        Self {
            space_id: thread.space_id.clone(),
            number: Some(thread.number),
            name: thread.name.clone(),
        }
    }
}

/// What a post's event says of it: its text, who sent it from which
/// space, and whom a forward passed the thread to, `Some(None)` for the
/// user.
pub(super) struct Posted<'a> {
    pub(super) text: &'a str,
    pub(super) sender: Sender,
    pub(super) space: Option<&'a ThreadSpace>,
    pub(super) forwards: Option<Option<&'a ThreadSpace>>,
}

/// Record `event` of the thread `subject`, none when it names no
/// numbered thread.
pub(super) fn record(tx: &Write<'_>, subject: &Subject, event: Option<SpaceEvent>) -> Result<()> {
    match event {
        Some(event) => shoal_store::journal::append(tx, &subject.space_id, event),
        None => Ok(()),
    }
}

/// The event of the thread `subject` without a post, none while its space
/// has no number.
fn thread(subject: &Subject) -> Option<ThreadEvent> {
    Some(ThreadEvent {
        number: subject.number?,
        name: subject.name.clone(),
        text: None,
        sender: None,
        to: None,
        outcome: None,
    })
}

pub(super) fn opened(subject: &Subject) -> Option<SpaceEvent> {
    let thread = Box::new(thread(subject)?);
    Some(SpaceEvent::ThreadOpened { thread })
}

/// The event of resolving `subject` with `outcome`, or reopening it
/// without one.
pub(super) fn resolved(subject: &Subject, outcome: Option<&Outcome>) -> Option<SpaceEvent> {
    let mut thread = thread(subject)?;
    thread.outcome = outcome.map(Outcome::kind);
    let thread = Box::new(thread);
    Some(SpaceEvent::ThreadResolved { thread })
}

pub(super) fn posted(subject: &Subject, post: &Posted<'_>) -> Option<SpaceEvent> {
    let mut thread = thread(subject)?;
    thread.text = Some(post.text.to_owned());
    thread.sender = Some(sender(post.sender, post.space));
    thread.to = post.forwards.map(recipient);
    let thread = Box::new(thread);
    Some(match post.forwards {
        Some(_) => SpaceEvent::ThreadForwarded { thread },
        None => SpaceEvent::ThreadPosted { thread },
    })
}

/// The events of releasing `thread`, which held its posts: its opening,
/// then each post it held that forwards nothing.
pub(super) fn released(subject: &Subject, thread: &Thread) -> Vec<SpaceEvent> {
    let posts = (thread.posts.iter())
        .filter(|post| post.forwarded_to.is_none())
        .map(|post| Posted {
            text: &post.post.text,
            sender: post.sender,
            space: post.space.as_ref(),
            forwards: None,
        });
    let posted = posts.map(|post| posted(subject, &post));
    std::iter::once(opened(subject))
        .chain(posted)
        .flatten()
        .collect()
}

/// Who sent a post, as text names them: the space by its name, else the
/// user or Shoal.
fn sender(sender: Sender, space: Option<&ThreadSpace>) -> String {
    match (space.and_then(|space| space.name.as_ref()), sender) {
        (Some(name), _) => name.to_string(),
        (None, Sender::User) => "the user".to_owned(),
        (None, Sender::Space | Sender::Shoal) => "Shoal".to_owned(),
    }
}

/// Whom a forward passed the thread to, as text names them: the space by
/// its name, else its ID, or the user.
fn recipient(to: Option<&ThreadSpace>) -> String {
    match to {
        None => "the user".to_owned(),
        Some(space) => match &space.name {
            Some(name) => name.to_string(),
            None => space.id.to_string(),
        },
    }
}

#[cfg(test)]
mod tests;
