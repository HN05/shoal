//! A thread that holds its posts, as a pending review's does, records no
//! events until it releases them.
use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::events::{SpaceEvent, ThreadEvent};
use shoal_protocol::threads::{Outcome, Sender, Thread, ThreadSpace};
use shoal_store::Write;

use crate::item_numbers::ItemNumber;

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

/// `forwards` is `Some(None)` for a forward to the user.
pub(super) struct Posted<'a> {
    pub(super) text: &'a str,
    pub(super) sender: Sender,
    pub(super) space: Option<&'a ThreadSpace>,
    pub(super) forwards: Option<Option<&'a ThreadSpace>>,
}

pub(super) fn record(tx: &Write<'_>, subject: &Subject, event: Option<SpaceEvent>) -> Result<()> {
    match event {
        Some(event) => shoal_store::journal::append(tx, &subject.space_id, event),
        None => Ok(()),
    }
}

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

fn sender(sender: Sender, space: Option<&ThreadSpace>) -> String {
    match (space.and_then(|space| space.name.as_ref()), sender) {
        (Some(name), _) => name.to_string(),
        (None, Sender::User) => "the user".to_owned(),
        (None, Sender::Space | Sender::Shoal) => "Shoal".to_owned(),
    }
}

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
