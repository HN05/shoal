//! Kept only in memory, since a request ends with the daemon that took it.
use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use anyhow::{Result, anyhow};
use shoal_ids::space_ids::SpaceId;
use shoal_store::operations::OperationId;
use shoal_terminal::sessions::Origin;
use tokio::sync::oneshot;

use crate::control::RestartWaits;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    Ran(Option<Origin>),
    /// The restart goes on once the stopped agent's processes exit. A later
    /// request hears the issue too.
    Waits(String),
    Failed(String),
    /// The restart's stop never reached the agent, so the daemon begins it
    /// again. Only the daemon's own action hears this; a request goes on
    /// waiting for the restart of its generation.
    Undelivered,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Waiter {
    Request,
    /// It begins again where its stop never reached the agent.
    Action(OperationId),
}

#[derive(Debug)]
pub struct Undelivered;

impl std::fmt::Display for Undelivered {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the restart's stop did not reach the agent")
    }
}

impl std::error::Error for Undelivered {}

pub type Receiver = oneshot::Receiver<Result<Option<Origin>>>;

type Sender = oneshot::Sender<Result<Option<Origin>>>;

#[derive(Debug)]
struct Waits {
    waiter: Waiter,
    asked_by: Option<SpaceId>,
    sender: Sender,
}

type Waiting = HashMap<OperationId, Vec<Waits>>;

/// They go on waiting for the restart that superseded theirs.
#[derive(Debug, Default)]
pub struct Adopted(Vec<Waits>);

impl Adopted {
    pub fn fail(self, reason: &str) {
        for Waits { sender, .. } in self.0 {
            let _ = sender.send(Err(anyhow!(reason.to_owned())));
        }
    }
}

#[derive(Clone, Default)]
pub struct Answers {
    waiting: Arc<Mutex<Waiting>>,
}

impl Answers {
    /// The transaction that records the request adds the waiter, so the answer of a
    /// later one, which follows that commit, reaches it.
    pub fn wait(
        &self,
        generation: OperationId,
        waiter: Waiter,
        asked_by: Option<SpaceId>,
    ) -> Receiver {
        let (sender, receiver) = oneshot::channel();
        let mut waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        waiting.entry(generation).or_default().push(Waits {
            waiter,
            asked_by,
            sender,
        });
        receiver
    }

    pub(super) fn acted_on(&self, generation: OperationId) -> Vec<OperationId> {
        let waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        (waiting.get(&generation).into_iter().flatten())
            .filter_map(|waits| match waits.waiter {
                Waiter::Action(kept) => Some(kept),
                Waiter::Request => None,
            })
            .collect()
    }

    pub(super) fn any_request(&self, generation: OperationId, asked_by: Option<&SpaceId>) -> bool {
        let waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        (waiting.get(&generation).into_iter().flatten()).any(|waits| {
            waits.waiter == Waiter::Request
                && waits.asked_by.as_ref() == asked_by
                && !waits.sender.is_closed()
        })
    }

    /// The daemon's action on the restart hears that it no longer begins, so it
    /// lets go of it.
    pub fn supersede(&self, generation: OperationId) -> Adopted {
        let mut waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        let all = waiting.remove(&generation).unwrap_or_default();
        let (requests, actions): (Vec<_>, Vec<_>) =
            (all.into_iter()).partition(|waits| waits.waiter == Waiter::Request);
        for Waits { sender, .. } in actions {
            let _ = sender.send(Err(Undelivered.into()));
        }
        Adopted(requests)
    }

    /// The transaction that records the superseding restart adopts them, so its
    /// answers reach them.
    pub fn adopt(&self, generation: OperationId, adopted: Adopted) {
        if adopted.0.is_empty() {
            return;
        }
        let mut waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        waiting.entry(generation).or_default().extend(adopted.0);
    }

    pub fn answer(&self, generation: OperationId, answer: &Answer) {
        let mut waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        let all = waiting.remove(&generation).unwrap_or_default();
        let (answered, kept): (Vec<_>, Vec<_>) = (all.into_iter()).partition(|waits| {
            *answer != Answer::Undelivered || matches!(waits.waiter, Waiter::Action(_))
        });
        if !kept.is_empty() {
            waiting.insert(generation, kept);
        }
        for Waits { sender, .. } in answered {
            let _ = sender.send(match answer {
                Answer::Ran(place) => Ok(place.clone()),
                Answer::Waits(issue) => Err(RestartWaits(issue.clone()).into()),
                Answer::Failed(reason) => Err(anyhow!(reason.clone())),
                Answer::Undelivered => Err(Undelivered.into()),
            });
        }
    }
}

pub async fn restarted(answer: Receiver) -> Result<Option<Origin>> {
    answer
        .await
        .unwrap_or_else(|_| Err(anyhow!("the agent did not start again")))
}
