//! Writes the user made that are not yet confirmed. Each shows in the view
//! models at once as pending, until it is confirmed or rolled back with the
//! daemon's reason. `docs/design/quay.md`, under Cache, says what confirms
//! each.
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{
    alerts::Sender,
    approvals::{ApprovalRequest, DecisionStatus},
    item_numbers::ItemNumber,
    space_names::SpaceName,
    time::UnixTime,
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
    /// Approve or deny the approval request `shown`.
    Decide {
        shown: ShownRequest,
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

/// An approval request as the user was shown it. A decision binds to that
/// record, so a request that took its number since is never decided by it.
#[derive(Debug, Clone)]
pub struct ShownRequest(Box<ApprovalRequest>);

impl ShownRequest {
    pub fn new(request: ApprovalRequest) -> Self {
        Self(Box::new(request))
    }

    pub fn number(&self) -> ItemNumber {
        self.0.number
    }

    pub fn request(&self) -> &ApprovalRequest {
        &self.0
    }

    /// Whether `request` is the record shown: the same number, key and
    /// creation, which a request that reused its number does not share.
    pub fn is(&self, request: &ApprovalRequest) -> bool {
        let shown = &self.0;
        (shown.number, &shown.key, shown.created_at)
            == (request.number, &request.key, request.created_at)
    }
}

impl PartialEq for ShownRequest {
    fn eq(&self, other: &Self) -> bool {
        self.is(&other.0)
    }
}

impl Eq for ShownRequest {}

/// A new space with an agent working on `task`. As with `shoal start`,
/// a branch gives the space a worktree on it, and the daemon decides the
/// rest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Start {
    pub repository: RepositoryId,
    pub branch: Option<String>,
    pub task: String,
}

/// What the daemon answered a write with, before its change arrived.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Accepted {
    /// The space a start created.
    pub created: Option<SpaceId>,
    /// Whether the daemon started what a decision approved, such as a push.
    /// The request then stays pending until it ends, and again if it fails,
    /// for the user to approve once more.
    pub started: bool,
}

/// A write that no subscription has confirmed yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pending {
    pub id: WriteId,
    pub write: Write,
    pub issued_at: UnixTime,
    /// Set once the daemon accepted the write.
    pub accepted: Option<Accepted>,
    /// The newest post of the thread an answer goes to when it was issued.
    baseline: i64,
}

impl Pending {
    /// Whether the daemon accepted the write and the replica shows its
    /// change, or else, for a write whose change a later one can hide, the
    /// daemon accepted it. A change can arrive before a refusal, as when
    /// another client resolves the thread an answer goes to.
    fn confirmed(&self, replica: &Replica) -> bool {
        let Some(accepted) = &self.accepted else {
            return false;
        };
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
            // A request whose approved push runs stays pending, and again if
            // the push fails: the daemon's answer settles the decision.
            Write::Decide { shown, .. } => {
                accepted.started
                    || !(replica.approvals()).any(|request| {
                        shown.is(request) && request.status == DecisionStatus::Pending
                    })
            }
            // Its alert lasts only until the agent reads it, which can come
            // before any subscription reports it.
            Write::Message { .. } => true,
            // Another client can rename the space again before any update
            // shows this name, which the daemon applied once it accepted it.
            Write::Rename { .. } => true,
            Write::Start(_) => {
                (accepted.created.as_ref()).is_some_and(|created| replica.space(created).is_some())
            }
        }
    }
}

impl Write {
    /// Whether this write replaces `earlier`, whose change no subscription
    /// shows once this one lands, as a later rename of the same space
    /// does.
    fn supersedes(&self, earlier: &Write) -> bool {
        match (self, earlier) {
            (Write::Rename { space, .. }, Write::Rename { space: renamed, .. }) => space == renamed,
            _ => false,
        }
    }
}

/// The newest post of the thread an answer goes to, which the confirming
/// post comes after.
fn baseline(write: &Write, replica: &Replica) -> i64 {
    match write {
        Write::Answer { thread, .. } => (replica.thread(*thread))
            .and_then(|thread| thread.posts.iter().map(|post| post.id).max())
            .unwrap_or(0),
        Write::Decide { .. } | Write::Message { .. } | Write::Rename { .. } | Write::Start(_) => 0,
    }
}

/// The writes awaiting confirmation, oldest first.
#[derive(Debug, Clone, Default)]
pub struct Writes {
    next: u64,
    pending: Vec<Pending>,
}

impl Writes {
    /// Record `write` as pending from `at`, against what `replica` holds,
    /// in place of the pending writes it supersedes.
    pub fn issue(&mut self, write: Write, replica: &Replica, at: UnixTime) -> WriteId {
        self.pending
            .retain(|pending| !write.supersedes(&pending.write));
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

    /// The decision pending on `request`: approve or deny.
    pub fn decision_on(&self, request: &ApprovalRequest) -> Option<bool> {
        self.pending().find_map(|pending| match &pending.write {
            Write::Decide { shown, approve } if shown.is(request) => Some(*approve),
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
