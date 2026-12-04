//! The requests that wait for a restart under way, by the restart's
//! generation: the one part of a restart the daemon keeps in memory, since a
//! request ends with the daemon that took it.
use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use anyhow::{Result, anyhow};
use shoal_core::sessions::Origin;
use shoal_store::operations::OperationId;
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
    /// daemon to begin it again.
    Undelivered,
}

/// What a request for a restart whose stop never reached the agent hears,
/// which leaves the request to wait for the restart the daemon kept.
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

/// The requests that wait for each restart under way.
#[derive(Clone, Default)]
pub struct Answers {
    waiting: Arc<Mutex<HashMap<OperationId, Vec<Sender>>>>,
}

impl Answers {
    /// A request that waits for the restart of `generation`. A transaction
    /// that records the request adds it, so the answer of a later one,
    /// which follows that one's commit, reaches it.
    pub fn wait(&self, generation: OperationId) -> Receiver {
        let (sender, receiver) = oneshot::channel();
        let mut waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        waiting.entry(generation).or_default().push(sender);
        receiver
    }

    /// Answer each request that waits for the restart of `generation`.
    pub fn answer(&self, generation: OperationId, answer: &Answer) {
        let mut waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        for sender in waiting.remove(&generation).unwrap_or_default() {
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
