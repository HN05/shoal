use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{
    agent::Agent,
    alerts::{Alert, MarkedAlert, Sender},
    approvals::{ApprovalRequest, DecisionStatus},
    config::modes::ModeName,
    item_numbers::ItemNumber,
    removal::UnsavedWork,
    space_names::SpaceName,
    threads::Answer,
    time::UnixTime,
};

use crate::{replica::Replica, starts::TitledItem};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WriteId(u64);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Write {
    Answer {
        thread: ItemNumber,
        text: String,
    },
    Pick(Pick),
    Decide {
        shown: ShownRequest,
        approve: bool,
    },
    /// Cancel the turn the space's agent works on.
    Interrupt {
        space: SpaceId,
    },
    Message {
        space: SpaceId,
        text: String,
    },
    ReadAlerts(Vec<Alert>),
    /// Remove the space, deleting only the `unsaved` work the user saw.
    Remove {
        space: SpaceId,
        unsaved: UnsavedWork,
        pooled: bool,
    },
    Rename {
        space: SpaceId,
        name: SpaceName,
    },
    /// Bring the space's stopped agent back.
    Resume {
        space: SpaceId,
    },
    Start(Start),
}

/// One of the actions that the surface of a thread's post offers, as the
/// user picked it. It names the post, so a surface posted since is never
/// answered by it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pick {
    pub thread: ItemNumber,
    pub post: i64,
    pub action: String,
    pub label: String,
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Start {
    pub repository: RepositoryId,
    pub branch: Option<String>,
    /// The branch the draft held where the start's mode takes none. The
    /// start leaves it out, and it returns to the draft with a refusal.
    pub unsent_branch: Option<String>,
    pub task: String,
    pub mode: Option<ModeName>,
    pub agent: Option<Agent>,
    /// The open issue or PR the thread starts on.
    pub item: Option<TitledItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Accepted {
    pub created: Option<SpaceId>,
    pub started: bool,
    /// The commands a resume found stopped and left so. The daemon forgets
    /// them once it answers, so only this answer names them.
    pub stopped_commands: Vec<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pending {
    pub id: WriteId,
    pub write: Write,
    pub issued_at: UnixTime,
    pub accepted: Option<Accepted>,
    baseline: i64,
}

impl Pending {
    /// A change can arrive before a refusal, as when another client
    /// resolves the thread an answer goes to.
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
            Write::Pick(pick) => {
                let Some(thread) = replica.thread(pick.thread) else {
                    return true;
                };
                (thread.posts.iter()).any(|post| {
                    let answers =
                        (post.post.answer.as_ref()).is_some_and(|answer| pick.answers(answer));
                    post.id > self.baseline && post.sender == Sender::User && answers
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
            // The agent's stage can change again before any subscription
            // reports this change, as when its next turn starts or its
            // launch fails.
            Write::Interrupt { .. } | Write::Resume { .. } => true,
            // Its alert lasts only until the agent reads it, which can come
            // before any subscription reports it.
            Write::Message { .. } => true,
            Write::ReadAlerts(marked) => !(replica.alerts())
                .any(|alert| !alert.read && marked.iter().any(|marked| same(marked, alert))),
            // The removal goes on after the daemon accepts it, and a step
            // that fails then reaches the user as an alert.
            Write::Remove { .. } => true,
            // Another client can rename the space again before any update
            // shows this name, which the daemon applied once it accepted it.
            Write::Rename { .. } => true,
            Write::Start(_) => {
                (accepted.created.as_ref()).is_some_and(|created| replica.space(created).is_some())
            }
        }
    }
}

impl Pick {
    fn answers(&self, answer: &Answer) -> bool {
        answer.post == Some(self.post) && answer.action == self.action
    }
}

/// Whether `alert` is `marked`. Each machine numbers its own alerts.
fn same(marked: &Alert, alert: &Alert) -> bool {
    let machine = |alert: &Alert| alert.machine.as_ref().map(|machine| machine.id.clone());
    MarkedAlert::of(marked).is(alert) && machine(marked) == machine(alert)
}

impl Write {
    fn supersedes(&self, earlier: &Write) -> bool {
        match (self, earlier) {
            (Write::Rename { space, .. }, Write::Rename { space: renamed, .. }) => space == renamed,
            _ => false,
        }
    }
}

fn baseline(write: &Write, replica: &Replica) -> i64 {
    match write {
        Write::Answer { thread, .. } | Write::Pick(Pick { thread, .. }) => (replica
            .thread(*thread))
        .and_then(|thread| thread.posts.iter().map(|post| post.id).max())
        .unwrap_or(0),
        Write::Decide { .. }
        | Write::Interrupt { .. }
        | Write::Message { .. }
        | Write::ReadAlerts(_)
        | Write::Remove { .. }
        | Write::Rename { .. }
        | Write::Resume { .. }
        | Write::Start(_) => 0,
    }
}

#[derive(Debug, Clone, Default)]
pub struct Writes {
    next: u64,
    pending: Vec<Pending>,
}

impl Writes {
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

    pub fn accept(&mut self, id: WriteId, accepted: Accepted, replica: &Replica) {
        if let Some(pending) = self.pending.iter_mut().find(|pending| pending.id == id) {
            pending.accepted = Some(accepted);
        }
        self.confirm(replica);
    }

    pub fn refuse(&mut self, id: WriteId) -> Option<Pending> {
        let index = self.pending.iter().position(|pending| pending.id == id)?;
        Some(self.pending.remove(index))
    }

    pub fn confirm(&mut self, replica: &Replica) {
        self.pending.retain(|pending| !pending.confirmed(replica));
    }

    pub fn pending(&self) -> impl Iterator<Item = &Pending> {
        self.pending.iter()
    }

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

    /// The space whose agent the pending write `id` resumes.
    pub fn resumed_by(&self, id: WriteId) -> Option<&SpaceId> {
        self.pending().find_map(|pending| match &pending.write {
            Write::Resume { space } if pending.id == id => Some(space),
            _ => None,
        })
    }

    /// Whether an interrupt or a resume of the agent of `space` is on its
    /// way.
    pub fn controls_agent_of(&self, space: &SpaceId) -> bool {
        self.pending().any(|pending| match &pending.write {
            Write::Interrupt { space: controlled } | Write::Resume { space: controlled } => {
                controlled == space
            }
            _ => false,
        })
    }

    /// Whether a removal of `space` is on its way.
    pub fn removes(&self, space: &SpaceId) -> bool {
        self.pending().any(|pending| match &pending.write {
            Write::Remove { space: removed, .. } => removed == space,
            _ => false,
        })
    }

    pub fn decision_on(&self, request: &ApprovalRequest) -> Option<bool> {
        self.pending().find_map(|pending| match &pending.write {
            Write::Decide { shown, approve } if shown.is(request) => Some(*approve),
            _ => None,
        })
    }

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

    /// The pick on its way to the thread `thread`.
    pub fn pick_in(&self, thread: ItemNumber) -> Option<&Pick> {
        self.pending().find_map(|pending| match &pending.write {
            Write::Pick(pick) if pick.thread == thread => Some(pick),
            _ => None,
        })
    }

    /// Whether a mark of `alert` as read is on its way.
    pub fn reads(&self, alert: &Alert) -> bool {
        self.pending().any(|pending| match &pending.write {
            Write::ReadAlerts(marked) => marked.iter().any(|marked| same(marked, alert)),
            _ => false,
        })
    }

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

    pub fn starts(&self) -> impl Iterator<Item = (&Pending, &Start)> {
        self.pending().filter_map(|pending| match &pending.write {
            Write::Start(start) => Some((pending, start)),
            _ => None,
        })
    }
}

#[cfg(test)]
mod tests;
