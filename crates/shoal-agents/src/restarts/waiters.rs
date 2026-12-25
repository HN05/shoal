//! Only the holder of the space's decision claim changes these. They stay until
//! the restart's outcome is known, so whatever carries it out, or supersedes it,
//! finds them.
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_store::operations::OperationId;
use tokio::sync::oneshot;

use crate::model::RestartOutcome;

pub(super) struct Waiter {
    asked_by: Option<SpaceId>,
    answer: oneshot::Sender<Result<RestartOutcome, String>>,
}

pub(super) type RecordedAnswer = oneshot::Receiver<Result<RestartOutcome, String>>;

type Waiting = HashMap<SpaceId, Vec<(OperationId, Waiter)>>;

#[derive(Clone, Default)]
pub(super) struct Waiters(Arc<Mutex<Waiting>>);

impl Waiters {
    fn lock(&self) -> MutexGuard<'_, Waiting> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn take(&self, id: &SpaceId, generation: OperationId) -> Vec<Waiter> {
        let mut waiters = self.lock();
        let Some(all) = waiters.remove(id) else {
            return Vec::new();
        };
        let (taken, kept): (Vec<_>, Vec<_>) =
            (all.into_iter()).partition(|(waits_for, _)| *waits_for == generation);
        if !kept.is_empty() {
            waiters.insert(id.clone(), kept);
        }
        taken.into_iter().map(|(_, waiter)| waiter).collect()
    }

    pub(super) fn wait(
        &self,
        id: &SpaceId,
        generation: OperationId,
        asked_by: Option<SpaceId>,
        waiting: Vec<Waiter>,
    ) -> RecordedAnswer {
        let (sender, answer) = oneshot::channel();
        let waiter = Waiter {
            asked_by,
            answer: sender,
        };
        let mut waiters = self.lock();
        let waiting = waiting.into_iter().chain([waiter]);
        let entries = waiters.entry(id.clone()).or_default();
        entries.extend(waiting.map(|waiter| (generation, waiter)));
        answer
    }

    pub(super) fn any_waits(
        &self,
        id: &SpaceId,
        generation: OperationId,
        asked_by: Option<&SpaceId>,
    ) -> bool {
        (self.lock().get(id).into_iter().flatten()).any(|(waits_for, waiter)| {
            *waits_for == generation
                && waiter.asked_by.as_ref() == asked_by
                && !waiter.answer.is_closed()
        })
    }

    pub(super) fn waiting(&self) -> HashMap<SpaceId, HashSet<OperationId>> {
        (self.lock().iter())
            .map(|(id, waiting)| (id.clone(), waiting.iter().map(|(at, _)| *at).collect()))
            .collect()
    }
}

pub(super) fn answer_all(waiting: Vec<Waiter>, outcome: &Result<RestartOutcome>) {
    let answer = || match outcome {
        Ok(outcome) => Ok(outcome.clone()),
        Err(error) => Err(format!("{error:#}")),
    };
    for waiter in waiting {
        // The request may have gone with its client.
        let _ = waiter.answer.send(answer());
    }
}
