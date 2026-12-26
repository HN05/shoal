//! The requests that wait for a restart under way, by the restart's
//! generation: the one part of a restart the daemon keeps in memory, since a
//! request ends with the daemon that took it.
use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use anyhow::{Result, anyhow};
use shoal_ids::space_ids::SpaceId;
use shoal_store::operations::OperationId;
use shoal_terminal::sessions::Origin;
use tokio::sync::oneshot;

use crate::control::RestartWaits;

/// What the requests for a restart hear.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    /// The agent runs again, in this place when its wrapper runs in a
    /// terminal host.
    Ran(Option<Origin>),
    /// The restart goes on once the stopped agent's processes exit, which
    /// this issue keeps from being proven; a later request hears it too.
    Waits(String),
    /// The agent does not run again, for this reason.
    Failed(String),
    /// The restart's stop never reached the agent, so it waits for the
    /// daemon to begin it again. Only the daemon's own action on it hears
    /// this; a request goes on waiting for the restart of its generation.
    Undelivered,
}

/// Who waits for a restart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Waiter {
    /// A request for it.
    Request,
    /// The daemon's own action on the restart of this generation, which it
    /// kept, and which it lets begin again once its stop never reached the
    /// agent.
    Action(OperationId),
}

/// What the daemon's action on a restart whose stop never reached the agent
/// hears.
#[derive(Debug)]
pub struct Undelivered;

impl std::fmt::Display for Undelivered {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the restart's stop did not reach the agent")
    }
}

impl std::error::Error for Undelivered {}

/// What a request for a restart under way receives once it is answered.
pub type Receiver = oneshot::Receiver<Result<Option<Origin>>>;

type Sender = oneshot::Sender<Result<Option<Origin>>>;

/// One that waits for a restart under way.
#[derive(Debug)]
struct Waits {
    waiter: Waiter,
    /// The space that asked; none for the user.
    asked_by: Option<SpaceId>,
    sender: Sender,
}

/// Who waits for each restart under way, by its generation.
type Waiting = HashMap<OperationId, Vec<Waits>>;

/// Those that waited for a restart a newer one superseded, which go on
/// waiting for the newer one.
#[derive(Debug, Default)]
pub struct Adopted(Vec<Waits>);

impl Adopted {
    /// Tell each that no restart takes them over, for `reason`.
    pub fn fail(self, reason: &str) {
        for Waits { sender, .. } in self.0 {
            // The request may have gone with its client.
            let _ = sender.send(Err(anyhow!(reason.to_owned())));
        }
    }
}

/// The requests that wait for each restart under way.
#[derive(Clone, Default)]
pub struct Answers {
    waiting: Arc<Mutex<Waiting>>,
}

impl Answers {
    /// `waiter`, which waits for the restart of `generation` that `asked_by`
    /// asked for. A transaction that records the request adds it, so the
    /// answer of a later one, which follows that one's commit, reaches it.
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

    /// The generations of the kept restarts that the daemon carries out as
    /// the restart of `generation`, which one that joined it differs from.
    pub(super) fn acted_on(&self, generation: OperationId) -> Vec<OperationId> {
        let waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        (waiting.get(&generation).into_iter().flatten())
            .filter_map(|waits| match waits.waiter {
                Waiter::Action(kept) => Some(kept),
                Waiter::Request => None,
            })
            .collect()
    }

    /// Whether a request of `asked_by` still waits for the restart of
    /// `generation`, whose client has not gone.
    pub(super) fn any_request(&self, generation: OperationId, asked_by: Option<&SpaceId>) -> bool {
        let waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        (waiting.get(&generation).into_iter().flatten()).any(|waits| {
            waits.waiter == Waiter::Request
                && waits.asked_by.as_ref() == asked_by
                && !waits.sender.is_closed()
        })
    }

    /// Take the requests that wait for the restart of `generation`, which a
    /// newer restart supersedes. The daemon's action on it hears that it no
    /// longer begins, so it lets go of the restart.
    pub fn supersede(&self, generation: OperationId) -> Adopted {
        let mut waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        let all = waiting.remove(&generation).unwrap_or_default();
        let (requests, actions): (Vec<_>, Vec<_>) =
            (all.into_iter()).partition(|waits| waits.waiter == Waiter::Request);
        for Waits { sender, .. } in actions {
            // The action may have ended already.
            let _ = sender.send(Err(Undelivered.into()));
        }
        Adopted(requests)
    }

    /// Have `adopted` wait for the restart of `generation`, which
    /// superseded the one they waited for. A transaction that records that
    /// restart adopts them, so its answers reach them.
    pub fn adopt(&self, generation: OperationId, adopted: Adopted) {
        if adopted.0.is_empty() {
            return;
        }
        let mut waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        waiting.entry(generation).or_default().extend(adopted.0);
    }

    /// Answer each that waits for the restart of `generation` and hears
    /// `answer`.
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
            // The request may have gone with its client.
            let _ = sender.send(match answer {
                Answer::Ran(place) => Ok(place.clone()),
                Answer::Waits(issue) => Err(RestartWaits(issue.clone()).into()),
                Answer::Failed(reason) => Err(anyhow!(reason.clone())),
                Answer::Undelivered => Err(Undelivered.into()),
            });
        }
    }
}

/// How the restart `answer` answers ended.
pub async fn restarted(answer: Receiver) -> Result<Option<Origin>> {
    answer
        .await
        .unwrap_or_else(|_| Err(anyhow!("the agent did not start again")))
}
