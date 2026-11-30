//! Writes the user made that no subscription has confirmed yet. Each shows
//! in the view models at once as pending. It is confirmed once its change
//! arrives through a subscription, or rolled back with the daemon's reason
//! when the daemon refuses it.
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{
    alerts::Sender, approvals::DecisionStatus, item_numbers::ItemNumber, model::SpaceKind,
    space_names::SpaceName, time::UnixTime,
};

use crate::replica::Replica;

/// What tells one write apart from the others while it is pending.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WriteId(u64);

/// A change the user asks the daemon for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Write {
    /// Post `text` in the thread `thread`, as the user.
    Answer {
        thread: ItemNumber,
        text: String,
    },
    /// Approve or deny the approval request `approval`.
    Decide {
        approval: ItemNumber,
        approve: bool,
    },
    /// Send `text` to the agent of `space`.
    Message {
        space: SpaceId,
        text: String,
    },
    Rename {
        space: SpaceId,
        name: SpaceName,
    },
    /// Start an agent in a new space.
    Start(Start),
}

/// A new space with an agent working on `task`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Start {
    pub repository: RepositoryId,
    /// A workspace, which starts on `branch`, or a chat.
    pub environment: SpaceKind,
    pub branch: Option<String>,
    pub task: String,
}

/// What the daemon answered a write with, before its change arrived.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Accepted {
    /// The space a start created.
    pub created: Option<SpaceId>,
}

/// A write that no subscription has confirmed yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pending {
    pub id: WriteId,
    pub write: Write,
    pub issued_at: UnixTime,
    /// Set once the daemon accepted the write.
    pub accepted: Option<Accepted>,
    /// The newest post or alert the replica held when the write was issued,
    /// which the confirming one comes after.
    baseline: i64,
}

impl Pending {
    fn confirmed(&self, replica: &Replica) -> bool {
        match &self.write {
            Write::Answer { thread, text } => {
                let Some(thread) = replica.thread(*thread) else {
                    // A resolved thread leaves the subscription.
                    return true;
                };
                (thread.posts.iter()).any(|post| {
                    post.id > self.baseline
                        && post.sender == Sender::User
                        && post.post.text == *text
                })
            }
            Write::Decide { approval, .. } => !replica.approvals().any(|request| {
                request.number == *approval && request.status == DecisionStatus::Pending
            }),
            Write::Message { space, text } => replica.alerts().any(|alert| {
                alert.seq > self.baseline
                    && alert.sender == Sender::User
                    && alert.recipient.as_ref().is_some_and(|to| to.id == *space)
                    && alert.message == *text
            }),
            Write::Rename { space, name } => replica
                .space(space)
                .is_some_and(|record| record.space.name == *name),
            Write::Start(_) => (self.accepted.as_ref())
                .and_then(|accepted| accepted.created.as_ref())
                .is_some_and(|created| replica.space(created).is_some()),
        }
    }
}

/// The newest post or alert in `replica` that a confirmation of `write`
/// must come after.
fn baseline(write: &Write, replica: &Replica) -> i64 {
    match write {
        Write::Answer { thread, .. } => (replica.thread(*thread))
            .and_then(|thread| thread.posts.iter().map(|post| post.id).max())
            .unwrap_or(0),
        Write::Message { .. } => replica.alerts().map(|alert| alert.seq).max().unwrap_or(0),
        Write::Decide { .. } | Write::Rename { .. } | Write::Start(_) => 0,
    }
}

/// The writes awaiting confirmation, oldest first.
#[derive(Debug, Clone, Default)]
pub struct Writes {
    next: u64,
    pending: Vec<Pending>,
}

impl Writes {
    /// Record `write` as pending from `at`, against what `replica` holds.
    pub fn issue(&mut self, write: Write, replica: &Replica, at: UnixTime) -> WriteId {
        self.next += 1;
        let id = WriteId(self.next);
        self.pending.push(Pending {
            id,
            baseline: baseline(&write, replica),
            write,
            issued_at: at,
            accepted: None,
        });
        id
    }

    /// Record the daemon's acceptance of `id`, which `replica` may already
    /// confirm.
    pub fn accept(&mut self, id: WriteId, accepted: Accepted, replica: &Replica) {
        if let Some(pending) = self.pending.iter_mut().find(|pending| pending.id == id) {
            pending.accepted = Some(accepted);
        }
        self.confirm(replica);
    }

    /// Drop the write the daemon refused, returning it to roll back.
    pub fn refuse(&mut self, id: WriteId) -> Option<Pending> {
        let index = self.pending.iter().position(|pending| pending.id == id)?;
        Some(self.pending.remove(index))
    }

    /// Drop the writes `replica` confirms.
    pub fn confirm(&mut self, replica: &Replica) {
        self.pending.retain(|pending| !pending.confirmed(replica));
    }

    pub fn pending(&self) -> impl Iterator<Item = &Pending> {
        self.pending.iter()
    }

    /// The name `space` takes once its pending rename is confirmed.
    pub fn name_of(&self, space: &SpaceId) -> Option<&SpaceName> {
        self.pending
            .iter()
            .rev()
            .find_map(|pending| match &pending.write {
                Write::Rename {
                    space: renamed,
                    name,
                } if *renamed == *space => Some(name),
                _ => None,
            })
    }

    /// The decision pending on `approval`: approve or deny.
    pub fn decision_on(&self, approval: ItemNumber) -> Option<bool> {
        self.pending().find_map(|pending| match pending.write {
            Write::Decide {
                approval: decided,
                approve,
            } if decided == approval => Some(approve),
            _ => None,
        })
    }

    /// The pending answers in `thread`, oldest first.
    pub fn answers_in(&self, thread: ItemNumber) -> impl Iterator<Item = (&Pending, &str)> {
        self.pending()
            .filter_map(move |pending| match &pending.write {
                Write::Answer {
                    thread: answered,
                    text,
                } if *answered == thread => Some((pending, text.as_str())),
                _ => None,
            })
    }

    /// The pending messages to `space`'s agent, oldest first.
    pub fn messages_to<'a>(
        &'a self,
        space: &'a SpaceId,
    ) -> impl Iterator<Item = (&'a Pending, &'a str)> {
        self.pending()
            .filter_map(move |pending| match &pending.write {
                Write::Message { space: to, text } if to == space => Some((pending, text.as_str())),
                _ => None,
            })
    }

    /// The starts no space shows yet.
    pub fn starts(&self) -> impl Iterator<Item = (&Pending, &Start)> {
        self.pending().filter_map(|pending| match &pending.write {
            Write::Start(start) => Some((pending, start)),
            _ => None,
        })
    }
}

#[cfg(test)]
mod tests;
