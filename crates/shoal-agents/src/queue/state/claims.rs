//! The exclusive caches of one-shot runs, from what a waiting one needs to
//! the claim an ended one leaves for the next pass to release.
use std::collections::HashMap;

use shoal_ids::{cache_claim_ids::CacheClaimId, queue_entry_ids::QueueEntryId};

use shoal_schedule::snapshot::CommandRef;

use super::{
    AgentQueue, Measured, MeasuredKind, OneShot, OneShotAdmission, OneShotWork,
    command_waits::command_ref, oneshot_id,
};
use crate::cache_claims::{Claimant, Request};

impl AgentQueue {
    /// What the waiting run `id` claims as it is admitted; none for a run
    /// that needs no exclusive cache or has started.
    pub fn claims_of(&self, id: &QueueEntryId) -> Option<Request> {
        let number = super::oneshot_number(id)?;
        let oneshots = self.oneshots.lock().unwrap();
        (oneshots.runs.get(&number))
            .filter(|run| run.waits())
            .and_then(request)
    }

    /// The waiting runs that need exclusive caches, each with what it claims.
    pub fn claiming_waiters(&self) -> Vec<(CommandRef, Request)> {
        let oneshots = self.oneshots.lock().unwrap();
        (oneshots.runs.iter())
            .filter(|(_, run)| run.waits())
            .filter_map(|(number, run)| {
                Some((command_ref(oneshot_id(*number), run)?, request(run)?))
            })
            .collect()
    }

    /// The admitted commands that hold exclusive caches, by their claims.
    pub fn claiming_commands(&self) -> HashMap<CacheClaimId, CommandRef> {
        let oneshots = self.oneshots.lock().unwrap();
        (oneshots.runs.iter())
            .filter(|(_, run)| run.admitted.borrow().is_some())
            .filter(|(_, run)| is_command(run))
            .filter_map(|(number, run)| {
                let named = command_ref(oneshot_id(*number), run)?;
                Some((run.claim.clone()?, named))
            })
            .collect()
    }

    /// Let the waiting run `id` hold its caches by `claim`, which ends at
    /// once where the run went meanwhile. True where the run holds it.
    pub fn give_claim(&self, id: &QueueEntryId, claim: CacheClaimId) -> bool {
        let mut oneshots = self.oneshots.lock().unwrap();
        let run = super::oneshot_number(id)
            .and_then(|number| oneshots.runs.get_mut(&number))
            .filter(|run| run.waits() && run.claim.is_none());
        let unused = match run {
            Some(run) => {
                run.claim = Some(claim);
                None
            }
            None => Some(claim),
        };
        drop(oneshots);
        let given = unused.is_none();
        self.end_claims(unused);
        given
    }

    /// End the claim of the run `id`, which did not start.
    pub fn withdraw_claim(&self, id: &QueueEntryId) {
        let mut oneshots = self.oneshots.lock().unwrap();
        let claim = super::oneshot_number(id)
            .and_then(|number| oneshots.runs.get_mut(&number)?.claim.take());
        drop(oneshots);
        self.end_claims(claim);
    }

    /// Leave `claims` for the next pass to release.
    pub fn end_claims(&self, claims: impl IntoIterator<Item = CacheClaimId>) {
        let mut ended = self.ended_claims.lock().unwrap();
        let before = ended.len();
        ended.extend(claims);
        if ended.len() > before {
            self.wake();
        }
    }

    /// Keep `claims`, which a pass could not release, for a later one.
    pub fn keep_ended_claims(&self, claims: impl IntoIterator<Item = CacheClaimId>) {
        self.ended_claims.lock().unwrap().extend(claims);
    }

    pub fn take_ended_claims(&self) -> Vec<CacheClaimId> {
        std::mem::take(&mut *self.ended_claims.lock().unwrap())
    }
}

impl OneShotAdmission<'_> {
    /// What the run holds exclusive caches by; none before its admission or
    /// where it needs none.
    pub fn claim(&self) -> Option<CacheClaimId> {
        let oneshots = self.queue.oneshots.lock().unwrap();
        oneshots.runs.get(&self.number)?.claim.clone()
    }
}

fn request(run: &OneShot) -> Option<Request> {
    let OneShotWork::Measured(Measured {
        kind, exclusive, ..
    }) = &run.work
    else {
        return None;
    };
    let claimant = match kind {
        MeasuredKind::Command(_) => {
            Claimant::Space(run.serving.as_ref().map(|serving| serving.space.clone()))
        }
        MeasuredKind::SeedBuild { cache, .. } => Claimant::Warming(cache.clone()),
    };
    (!exclusive.is_empty()).then(|| Request {
        repository: run.repository.clone(),
        claimant,
        needs: exclusive.clone(),
    })
}

fn is_command(run: &OneShot) -> bool {
    let OneShotWork::Measured(measured) = &run.work else {
        return false;
    };
    matches!(measured.kind, MeasuredKind::Command(_))
}
