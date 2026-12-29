//! Runs of operations, each planned, recorded and only then carried out, so
//! that a crash at any point leaves a run its next attempt can settle.
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use anyhow::{Context as _, Result, ensure};
use shoal_privileged_protocol::{Answer, Perform, Refusal, RunId, Status};

use crate::{
    ledger::{Known, Ledger, Outcome},
    operations::{Operations, Performed, User},
    policy::Policy,
    trusted_files::{Owner, TrustedDirectory},
};

/// The size past which a ledger takes no run that adds a record. The bounded
/// number of other runs it keeps stays below [`READ_LIMIT`].
const FULL: usize = 8 * 1024 * 1024;
const READ_LIMIT: u64 = 16 * 1024 * 1024;

type LedgerOf<O> =
    Ledger<<O as Operations>::Request, <O as Operations>::Plan, <O as Operations>::Record>;

pub struct Runs<O> {
    operations: O,
    policy: PathBuf,
    owner: Owner,
    state: TrustedDirectory,
    turns: Mutex<HashMap<u32, Arc<Mutex<()>>>>,
}

impl<O: Operations> Runs<O> {
    pub fn open(operations: O, policy: &Path, state: &Path, owner: Owner) -> Result<Self> {
        Ok(Self {
            operations,
            policy: policy.to_owned(),
            owner,
            state: TrustedDirectory::open(state, owner)?,
            turns: Mutex::default(),
        })
    }

    /// The policy as it is now, so that root's changes hold from the next
    /// request on.
    fn policy(&self) -> Result<Policy<O::Grants>, Refusal> {
        Policy::load(&self.policy, self.owner).map_err(|error| {
            eprintln!("shoal-privileged: {error:#}");
            Refusal::Misconfigured
        })
    }

    pub fn authorize(&self, uid: u32) -> Result<(), Refusal> {
        self.with_grants(uid, |_| Ok(()))
    }

    pub fn status(&self, uid: u32) -> Result<Answer, Refusal> {
        self.with_grants(uid, |grants| {
            let operations = self.operations.status(grants);
            Ok(Answer::Status(Status { operations }))
        })
    }

    fn with_grants<T>(
        &self,
        uid: u32,
        then: impl FnOnce(&O::Grants) -> Result<T, Refusal>,
    ) -> Result<T, Refusal> {
        let policy = self.policy()?;
        then(policy.grants(uid).ok_or(Refusal::Denied)?)
    }

    /// Run what `uid` asks for, or answer as its earlier run ended.
    pub fn perform(&self, uid: u32, asked: Perform<O::Request>) -> Result<Answer, Refusal> {
        let Perform { id, operation } = asked;
        let turn = self.turn(uid);
        let _turn = locked(&turn);
        self.with_grants(uid, |grants| {
            let mut ledger = self.ledger(uid).map_err(unusable)?;
            let plan = match ledger.known(&id, &operation).map_err(Refusal::Rejected)? {
                Known::Settled(outcome) => return answered(outcome),
                Known::Interrupted(plan) => plan,
                Known::New => self.planned((uid, grants), &mut ledger, &id, operation)?,
            };
            answered(self.carry_out((uid, grants), &mut ledger, &id, &plan)?)
        })
    }

    /// Attempt the runs that an earlier process of the service left of `uid`,
    /// each only once. They wait while the policy does not name `uid`.
    pub fn recover(&self, uid: u32) -> Result<(), Refusal> {
        let turn = self.turn(uid);
        let _turn = locked(&turn);
        let mut ledger = self.ledger(uid).map_err(unusable)?;
        let interrupted = ledger.recoverable();
        if interrupted.is_empty() {
            return Ok(());
        }
        self.with_grants(uid, |grants| {
            for id in interrupted {
                let Some(plan) = ledger.recover(&id) else {
                    continue;
                };
                self.record(uid, &ledger).map_err(unusable)?;
                if let Err(refusal) = self.carry_out((uid, grants), &mut ledger, &id, &plan) {
                    eprintln!("shoal-privileged: run {id} of user {uid} still waits: {refusal:?}");
                }
            }
            Ok(())
        })
    }

    /// Whether a record stands for a protection that needs this process. An
    /// unreadable ledger may hold one.
    pub fn obliged(&self) -> bool {
        let obliged = |uid| -> Result<bool> {
            let turn = self.turn(uid);
            let _turn = locked(&turn);
            let ledger = self.ledger(uid)?;
            let mut records = ledger.records().values();
            Ok(records.any(|record| self.operations.obliges(record)))
        };
        (self.users()).map_or(true, |mut users| {
            users.any(|uid| obliged(uid).unwrap_or(true))
        })
    }

    fn planned(
        &self,
        (uid, grants): (u32, &O::Grants),
        ledger: &mut LedgerOf<O>,
        id: &RunId,
        request: O::Request,
    ) -> Result<O::Plan, Refusal> {
        let user = User {
            uid,
            grants,
            records: ledger.records(),
        };
        let plan = (self.operations.plan(&user, id, &request)).map_err(Refusal::Rejected)?;
        let adds_record = self.operations.adds_record(&plan);
        let full = || Refusal::Rejected("the service keeps too much of this user".to_owned());
        if adds_record && !ledger.has_room_for_record() {
            return Err(full());
        }
        ledger
            .plan(id.clone(), request, plan.clone())
            .map_err(Refusal::Rejected)?;
        let text = encoded::<O>(ledger).map_err(unusable)?;
        if adds_record && text.len() > FULL {
            return Err(full());
        }
        self.save(uid, &text).map_err(unusable)?;
        Ok(plan)
    }

    fn carry_out(
        &self,
        (uid, grants): (u32, &O::Grants),
        ledger: &mut LedgerOf<O>,
        id: &RunId,
        plan: &O::Plan,
    ) -> Result<Outcome, Refusal> {
        let user = User {
            uid,
            grants,
            records: ledger.records(),
        };
        let ended = match self.operations.perform(&user, plan) {
            Performed::Done(change) => Ok(change),
            Performed::Rejected(why) => Err(why),
            Performed::Unsettled(why) => return Err(Refusal::Unsettled(why)),
        };
        let outcome = ledger.settle(id, ended);
        self.record(uid, ledger).map_err(unusable)?;
        eprintln!("shoal-privileged: run {id} of user {uid}: {outcome:?}");
        Ok(outcome)
    }

    /// What lets one run of `uid` at a time work on their ledger.
    fn turn(&self, uid: u32) -> Arc<Mutex<()>> {
        locked(&self.turns).entry(uid).or_default().clone()
    }

    /// The users who have a ledger.
    pub fn users(&self) -> Result<impl Iterator<Item = u32>> {
        let names = self.state.names()?.into_iter();
        Ok(names.filter_map(|name| name.strip_suffix(".json")?.parse().ok()))
    }

    fn ledger(&self, uid: u32) -> Result<LedgerOf<O>> {
        let name = file_name(uid);
        match self.state.read(&name, READ_LIMIT)? {
            Some(text) => serde_json::from_str(&text).with_context(|| format!("parse {name}")),
            None => Ok(Ledger::default()),
        }
    }

    fn record(&self, uid: u32, ledger: &LedgerOf<O>) -> Result<()> {
        self.save(uid, &encoded::<O>(ledger)?)
    }

    fn save(&self, uid: u32, text: &[u8]) -> Result<()> {
        ensure!(
            u64::try_from(text.len())? <= READ_LIMIT,
            "the ledger is full"
        );
        let name = file_name(uid);
        (self.state.replace(&name, text)).with_context(|| format!("write {name}"))
    }
}

fn file_name(uid: u32) -> String {
    format!("{uid}.json")
}

fn encoded<O: Operations>(ledger: &LedgerOf<O>) -> Result<Vec<u8>> {
    serde_json::to_vec(ledger).context("encode the ledger")
}

fn answered(outcome: Outcome) -> Result<Answer, Refusal> {
    match outcome {
        Outcome::Done => Ok(Answer::Done),
        Outcome::Rejected(why) => Err(Refusal::Rejected(why)),
    }
}

/// The run stays as its ledger last recorded it, so asking again is safe.
fn unusable(error: anyhow::Error) -> Refusal {
    eprintln!("shoal-privileged: {error:#}");
    Refusal::Unsettled("the service cannot use its record of this user".to_owned())
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests;
