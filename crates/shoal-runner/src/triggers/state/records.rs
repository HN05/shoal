//! The records of the triggers' runtime state: each trigger's state, its
//! runs, the keys of the runs it started and the spaces it started for
//! subjects.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_forge_types::items::reference::ItemRef;
use shoal_ids::{firing_ids::FiringId, queue_entry_ids::QueueEntryId, space_ids::SpaceId};
use shoal_protocol::triggers::{RunOrigin, RunOutcome, TriggerRun};
use shoal_store::kinds::Index;
use shoal_store::{Key, Write};

use super::{FiringLaunch, Launching, State, Waiting};
use crate::time::UnixTime;

shoal_store::stored_record! {
    /// A trigger's state.
    pub(crate) StateKind(StoredState) kind trigger_states {
        const INDEXES: &'static [Index<StoredState>] = &[STATES_BY_SCOPE];

        fn key(state: &StoredState) -> Key {
            trigger_key(&state.scope, &state.name)
        }
    }
    schema = crate::SCHEMA;
    writer = StateWriter;
    samples = tests::states();
}

shoal_store::stored_record! {
    /// A run of a trigger, with what it waits to launch while it is
    /// queued.
    pub(crate) RunKind(StoredRun) kind trigger_runs {
        const INDEXES: &'static [Index<StoredRun>] = &[RUNS_BY_TRIGGER, RUNS_BY_SCOPE];

        fn key(run: &StoredRun) -> Key {
            run_key(run.id)
        }

        fn space(run: &StoredRun) -> Option<SpaceId> {
            run.space_id.clone()
        }
    }
    schema = crate::SCHEMA;
    writer = RunWriter;
    samples = tests::runs();
}

shoal_store::stored_record! {
    /// The key of a run a trigger started, kept until it expires.
    pub(crate) KeyKind(StoredKey) kind trigger_keys {
        const INDEXES: &'static [Index<StoredKey>] = &[KEYS_BY_SCOPE];

        fn key(kept: &StoredKey) -> Key {
            Key::of(&[&kept.scope, &kept.name, &kept.key])
        }
    }
    schema = crate::SCHEMA;
    writer = KeyWriter;
    samples = tests::keys();
}

shoal_store::stored_record! {
    /// The space a continuing trigger last started for a subject.
    pub(crate) SubjectKind(StoredSubject) kind trigger_subjects {
        const INDEXES: &'static [Index<StoredSubject>] = &[SUBJECTS_BY_TRIGGER, SUBJECTS_BY_SCOPE];

        fn key(subject: &StoredSubject) -> Key {
            Key::of(&[&subject.scope, &subject.name, &subject.subject])
        }

        fn space(subject: &StoredSubject) -> Option<SpaceId> {
            Some(subject.space_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = SubjectWriter;
    samples = tests::subjects();
}

/// The key of the trigger `name` of `scope`, which each kind's records of
/// one trigger share.
pub(crate) fn trigger_key(scope: &str, name: &str) -> Key {
    Key::of(&[scope, name])
}

fn run_key(id: i64) -> Key {
    Key::new(id.to_string())
}

const STATES_BY_SCOPE: Index<StoredState> = Index {
    name: "by_scope",
    key: |state| Some(Key::new(state.scope.as_str())),
};

const RUNS_BY_TRIGGER: Index<StoredRun> = Index {
    name: "by_trigger",
    key: |run| Some(trigger_key(&run.scope, &run.name)),
};

const RUNS_BY_SCOPE: Index<StoredRun> = Index {
    name: "by_scope",
    key: |run| Some(Key::new(run.scope.as_str())),
};

const KEYS_BY_SCOPE: Index<StoredKey> = Index {
    name: "by_scope",
    key: |kept| Some(Key::new(kept.scope.as_str())),
};

const SUBJECTS_BY_TRIGGER: Index<StoredSubject> = Index {
    name: "by_trigger",
    key: |subject| Some(trigger_key(&subject.scope, &subject.name)),
};

const SUBJECTS_BY_SCOPE: Index<StoredSubject> = Index {
    name: "by_scope",
    key: |subject| Some(Key::new(subject.scope.as_str())),
};

#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredState {
    scope: String,
    name: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    paused: bool,
    created_at: UnixTime,
    counted_from: UnixTime,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    last_fired_at: Option<UnixTime>,
}

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredRun {
    id: i64,
    scope: String,
    name: String,
    origin: RunOrigin,
    outcome: RunOutcome,
    at: UnixTime,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    space_id: Option<SpaceId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    queue_entry: Option<QueueEntryId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    item: Option<ItemRef>,
    /// What a queued run launches once it may, or what a launching run
    /// launches.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    launch: Option<Waiting>,
    /// The firing a launching run launches as, which its launch names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    firing: Option<FiringId>,
}

impl StoredRun {
    fn run(&self) -> TriggerRun {
        TriggerRun {
            at: self.at,
            origin: self.origin,
            outcome: self.outcome,
            reason: self.reason.clone(),
            space_id: self.space_id.clone(),
            queue_entry: self.queue_entry.clone(),
            item: self.item.clone(),
        }
    }

    /// The record of the run `id` of the trigger `name` of `scope`, as
    /// `run` holds it, with what it launches.
    fn of(id: i64, (scope, name): (&str, &str), run: &TriggerRun, launch: Pending) -> Self {
        Self {
            id,
            scope: scope.to_owned(),
            name: name.to_owned(),
            origin: run.origin,
            outcome: run.outcome,
            at: run.at,
            reason: run.reason.clone(),
            space_id: run.space_id.clone(),
            queue_entry: run.queue_entry.clone(),
            item: run.item.clone(),
            launch: launch.waiting,
            firing: launch.firing,
        }
    }

    /// What it launches, as it keeps that.
    fn pending(&self) -> Pending {
        Pending {
            waiting: self.launch.clone(),
            firing: self.firing.clone(),
        }
    }
}

/// What a run launches: a queued run's launch, or a launching run's, with
/// the firing it launches as.
#[derive(Default)]
struct Pending {
    waiting: Option<Waiting>,
    firing: Option<FiringId>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredKey {
    scope: String,
    name: String,
    key: String,
    expires_at: UnixTime,
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredSubject {
    scope: String,
    name: String,
    subject: String,
    space_id: SpaceId,
}

/// The key of a run a trigger started, kept until `expires_at`.
pub struct KeptKey {
    pub scope: String,
    pub name: String,
    pub key: String,
    pub expires_at: UnixTime,
}

pub fn state(state: &shoal_store::State, scope: &str, name: &str) -> Option<State> {
    let stored = state.get::<StateKind>(&trigger_key(scope, name))?;
    Some(State {
        paused: stored.paused,
        created_at: stored.created_at,
        counted_from: stored.counted_from,
        last_fired_at: stored.last_fired_at,
    })
}

pub fn keep_state(tx: &Write<'_>, scope: &str, name: &str, state: &State) {
    let stored = StoredState {
        scope: scope.to_owned(),
        name: name.to_owned(),
        paused: state.paused,
        created_at: state.created_at,
        counted_from: state.counted_from,
        last_fired_at: state.last_fired_at,
    };
    tx.put(&StateWriter::new(), stored);
}

/// Add `run` to the runs of the trigger `name` of `scope`, numbered after
/// every run before it, with what it waits to launch while queued: its ID.
pub fn add_run(
    tx: &Write<'_>,
    scope: &str,
    name: &str,
    run: &TriggerRun,
    waiting: Option<&Waiting>,
) -> i64 {
    let writer = RunWriter::new();
    let id = shoal_store::kind_ids::next(tx, &writer);
    let pending = Pending {
        waiting: waiting.cloned(),
        firing: None,
    };
    tx.put(&writer, StoredRun::of(id, (scope, name), run, pending));
    id
}

/// The trigger's runs by their IDs, newest first.
pub fn runs(state: &shoal_store::State, scope: &str, name: &str) -> Vec<(i64, TriggerRun)> {
    let mut runs: Vec<&StoredRun> = state
        .find::<RunKind>(&RUNS_BY_TRIGGER, &trigger_key(scope, name))
        .collect();
    runs.sort_by_key(|run| std::cmp::Reverse(run.id));
    runs.into_iter().map(|run| (run.id, run.run())).collect()
}

pub fn last_run(state: &shoal_store::State, scope: &str, name: &str) -> Option<(i64, TriggerRun)> {
    runs(state, scope, name).into_iter().next()
}

/// The trigger's oldest queued run, with what it waits to launch.
pub fn first_queued(
    state: &shoal_store::State,
    scope: &str,
    name: &str,
) -> Option<(i64, TriggerRun, Waiting)> {
    let queued = (state.find::<RunKind>(&RUNS_BY_TRIGGER, &trigger_key(scope, name)))
        .filter(|run| run.outcome == RunOutcome::Queued)
        .min_by_key(|run| run.id)?;
    let waiting = queued.launch.clone()?;
    Some((queued.id, queued.run(), waiting))
}

/// The trigger's launching runs, each with what it launches, once it
/// recorded that, and the firing it launches as.
pub fn launching(state: &shoal_store::State, scope: &str, name: &str) -> Vec<Launching> {
    (state.find::<RunKind>(&RUNS_BY_TRIGGER, &trigger_key(scope, name)))
        .filter(|run| run.outcome == RunOutcome::Launching)
        .map(|run| Launching {
            id: run.id,
            run: run.run(),
            launch: (run.firing.clone().zip(run.launch.clone()))
                .map(|(firing, waiting)| FiringLaunch { firing, waiting }),
        })
        .collect()
}

/// Record that the run `id` launches `waiting` as `firing`, before it
/// does.
pub fn begin_launch(tx: &Write<'_>, id: i64, firing: &FiringId, waiting: &Waiting) {
    let state = tx.state();
    let Some(stored) = state.get::<RunKind>(&run_key(id)) else {
        return;
    };
    let run = TriggerRun {
        outcome: RunOutcome::Launching,
        ..stored.run()
    };
    let pending = Pending {
        waiting: Some(waiting.clone()),
        firing: Some(firing.clone()),
    };
    let trigger = (stored.scope.as_str(), stored.name.as_str());
    tx.put(&RunWriter::new(), StoredRun::of(id, trigger, &run, pending));
}

/// Change the run `id` with `change`, when it is still kept.
pub fn amend_run(tx: &Write<'_>, id: i64, change: impl FnOnce(&mut TriggerRun)) {
    let state = tx.state();
    let Some(stored) = state.get::<RunKind>(&run_key(id)) else {
        return;
    };
    let mut run = stored.run();
    change(&mut run);
    let trigger = (stored.scope.as_str(), stored.name.as_str());
    let amended = StoredRun::of(id, trigger, &run, stored.pending());
    tx.put(&RunWriter::new(), amended);
}

/// Record how the queued or launching run `id` ended, as `settled` did,
/// keeping its time, origin and item, with what it waits to launch once
/// queued.
pub fn settle_run(
    tx: &Write<'_>,
    id: i64,
    settled: &TriggerRun,
    waiting: Option<&Waiting>,
) -> Option<TriggerRun> {
    let state = tx.state();
    let stored = state.get::<RunKind>(&run_key(id))?;
    let run = TriggerRun {
        outcome: settled.outcome,
        reason: settled.reason.clone(),
        space_id: settled.space_id.clone(),
        queue_entry: settled.queue_entry.clone(),
        ..stored.run()
    };
    let pending = Pending {
        waiting: waiting.cloned(),
        firing: None,
    };
    let trigger = (stored.scope.as_str(), stored.name.as_str());
    tx.put(&RunWriter::new(), StoredRun::of(id, trigger, &run, pending));
    Some(run)
}

pub fn forget_run(tx: &Write<'_>, id: i64) {
    tx.remove(&RunWriter::new(), &run_key(id));
}

/// The keys every trigger keeps.
pub fn keys(state: &shoal_store::State) -> Vec<KeptKey> {
    (state.all::<KeyKind>())
        .map(|kept| KeptKey {
            scope: kept.scope.clone(),
            name: kept.name.clone(),
            key: kept.key.clone(),
            expires_at: kept.expires_at,
        })
        .collect()
}

pub fn keep_key(tx: &Write<'_>, scope: &str, name: &str, key: &str, expires_at: UnixTime) {
    let kept = StoredKey {
        scope: scope.to_owned(),
        name: name.to_owned(),
        key: key.to_owned(),
        expires_at,
    };
    tx.put(&KeyWriter::new(), kept);
}

pub fn forget_key(tx: &Write<'_>, kept: &KeptKey) {
    let key = Key::of(&[&kept.scope, &kept.name, &kept.key]);
    tx.remove(&KeyWriter::new(), &key);
}

/// The space the trigger last started for each subject, by the subject's
/// key.
pub fn subjects(state: &shoal_store::State, scope: &str, name: &str) -> Vec<(String, SpaceId)> {
    (state.find::<SubjectKind>(&SUBJECTS_BY_TRIGGER, &trigger_key(scope, name)))
        .map(|subject| (subject.subject.clone(), subject.space_id.clone()))
        .collect()
}

pub fn keep_subject(tx: &Write<'_>, scope: &str, name: &str, subject: &str, space: &SpaceId) {
    let stored = StoredSubject {
        scope: scope.to_owned(),
        name: name.to_owned(),
        subject: subject.to_owned(),
        space_id: space.clone(),
    };
    tx.put(&SubjectWriter::new(), stored);
}

pub fn forget_subject(tx: &Write<'_>, scope: &str, name: &str, subject: &str) {
    tx.remove(&SubjectWriter::new(), &Key::of(&[scope, name, subject]));
}

/// Forget the state, runs, keys and subjects of the triggers of `scope`.
pub fn forget_scope(tx: &Write<'_>, scope: &str) {
    let state = tx.state();
    let scope_key = Key::new(scope);
    for stored in state.find::<StateKind>(&STATES_BY_SCOPE, &scope_key) {
        tx.remove(
            &StateWriter::new(),
            &trigger_key(&stored.scope, &stored.name),
        );
    }
    for run in state.find::<RunKind>(&RUNS_BY_SCOPE, &scope_key) {
        tx.remove(&RunWriter::new(), &run_key(run.id));
    }
    for kept in state.find::<KeyKind>(&KEYS_BY_SCOPE, &scope_key) {
        let key = Key::of(&[&kept.scope, &kept.name, &kept.key]);
        tx.remove(&KeyWriter::new(), &key);
    }
    for subject in state.find::<SubjectKind>(&SUBJECTS_BY_SCOPE, &scope_key) {
        let key = Key::of(&[&subject.scope, &subject.name, &subject.subject]);
        tx.remove(&SubjectWriter::new(), &key);
    }
}

#[cfg(test)]
mod tests;
