//! The last outcome of each workspace's review gate, which a check reuses
//! while its inputs stay the same, so that a merge queue's rounds repeat no
//! patch IDs.
use std::{
    collections::HashMap,
    sync::{Mutex, PoisonError},
};

use shoal_ids::space_ids::SpaceId;
use shoal_refs::CommitId;

use super::Gate;
use crate::{config::repo::ReviewUnit, reviews::Review};

/// What a gate's outcome follows from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Inputs {
    pub(crate) head: CommitId,
    pub(crate) base: CommitId,
    pub(crate) unit: ReviewUnit,
    pub(crate) reviews: Vec<Review>,
}

/// A gate's last refusal, or none, and the inputs it followed from.
struct Outcome {
    inputs: Inputs,
    refusal: Option<String>,
}

#[derive(Default)]
pub(crate) struct Attested {
    last: Mutex<HashMap<(SpaceId, Gate), Outcome>>,
}

impl Attested {
    /// The refusal, or none, that `inputs` last gave the workspace's gate.
    pub(crate) fn recall(
        &self,
        workspace: &SpaceId,
        gate: Gate,
        inputs: &Inputs,
    ) -> Option<Option<String>> {
        let last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        let outcome = last.get(&(workspace.clone(), gate))?;
        (outcome.inputs == *inputs).then(|| outcome.refusal.clone())
    }

    /// Keeps only the latest outcome of each workspace's gate.
    pub(crate) fn remember(
        &self,
        workspace: SpaceId,
        gate: Gate,
        inputs: Inputs,
        refusal: Option<String>,
    ) {
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        last.insert((workspace, gate), Outcome { inputs, refusal });
    }
}

#[cfg(test)]
mod tests;
