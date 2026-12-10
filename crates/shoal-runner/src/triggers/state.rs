//! Each trigger's runtime state in the store.
use anyhow::Result;
use shoal_ids::{
    firing_ids::FiringId, queue_entry_ids::QueueEntryId, repository_ids::RepositoryId,
    space_ids::SpaceId,
};
use shoal_protocol::launches::Launch;
use shoal_protocol::triggers::TriggerRun;
use shoal_store::Write;

use crate::time::UnixTime;

/// How many runs a trigger's history keeps, besides its queued run and
/// its last started one, which overlap reads.
pub const HISTORY: i64 = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct State {
    pub paused: bool,
    /// When Shoal first read the trigger.
    pub created_at: UnixTime,
    /// Its source counts the times it would fire after this.
    pub counted_from: UnixTime,
    /// The last firing that reached a run.
    pub last_fired_at: Option<UnixTime>,
}

impl State {
    /// A trigger Shoal first reads at `now`: active, counting from then.
    fn new(now: UnixTime) -> Self {
        Self {
            paused: false,
            created_at: now,
            counted_from: now,
            last_fired_at: None,
        }
    }

    /// This state once `paused` is set at `now`, none when it is already:
    /// a resume counts from `now`.
    fn paused_as(self, paused: bool, now: UnixTime) -> Option<Self> {
        (self.paused != paused).then_some(Self {
            paused,
            counted_from: if paused { self.counted_from } else { now },
            ..self
        })
    }

    /// The last firing, or before the first, when Shoal first read the
    /// trigger, which a firing's input names as the time before it.
    pub fn previous(&self) -> UnixTime {
        self.last_fired_at.unwrap_or(self.created_at)
    }
}

/// What a queued run launches once the agent of the trigger's last space
/// stops: its launch, and the key it keeps once started.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
pub struct Waiting {
    pub launch: Launch,
    pub key: Option<String>,
}

/// What a started run launched: the space it started, or the agent queue
/// entry of a new space's launch that waits there to open it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Started {
    Space(SpaceId),
    Entry(QueueEntryId),
}

impl Started {
    /// What a run that launched `space`, else `entry`, launched.
    pub(super) fn of(space: Option<SpaceId>, entry: Option<QueueEntryId>) -> Option<Self> {
        space.map(Self::Space).or(entry.map(Self::Entry))
    }

    pub fn columns(&self) -> (Option<&SpaceId>, Option<&QueueEntryId>) {
        match self {
            Self::Space(space) => (Some(space), None),
            Self::Entry(entry) => (None, Some(entry)),
        }
    }
}

impl std::fmt::Display for Started {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Space(space) => write!(f, "space {space}"),
            Self::Entry(entry) => write!(f, "queued launch {entry}"),
        }
    }
}

/// A run that launches, by its ID, as its firing recorded it: with what it
/// launches and the firing its launch names, once it recorded them before
/// it launched.
pub struct Launching {
    pub id: i64,
    pub run: TriggerRun,
    pub launch: Option<FiringLaunch>,
}

/// What a launching run launches, as the firing its launch names.
#[derive(Debug, Clone)]
pub struct FiringLaunch {
    pub firing: FiringId,
    pub waiting: Waiting,
}

pub struct Queued {
    pub id: i64,
    /// What it waits for: the trigger's last launch, until its agent stops.
    pub waits_for: Started,
    pub waiting: Waiting,
}

/// The state of the trigger `name` of `scope`, recorded as new and active
/// at `now` the first time it is read.
pub fn state(tx: &Write<'_>, scope: &str, name: &str, now: UnixTime) -> State {
    if let Some(state) = records::state(&tx.state(), scope, name) {
        return state;
    }
    let state = State::new(now);
    records::keep_state(tx, scope, name, &state);
    state
}

/// Pause the trigger, or resume it counting from `now`, so a resume never
/// catches up: its issues' delays start again too.
pub fn set_paused(
    db: &Write<'_>,
    scope: &str,
    name: &str,
    paused: bool,
    now: UnixTime,
) -> Result<()> {
    let Some(changed) = state(db, scope, name, now).paused_as(paused, now) else {
        return Ok(());
    };
    records::keep_state(db, scope, name, &changed);
    if !paused {
        crate::triggers::unowned::clock::forget(db, scope, name);
    }
    Ok(())
}

/// Have the trigger's source count from `to`.
pub fn count_from(db: &Write<'_>, scope: &str, name: &str, to: UnixTime) {
    amend_state(db, scope, name, |state| state.counted_from = to);
}

pub fn fired(db: &Write<'_>, scope: &str, name: &str, at: UnixTime) {
    amend_state(db, scope, name, |state| state.last_fired_at = Some(at));
}

/// Change the recorded state of the trigger with `change`, when it has one.
fn amend_state(db: &Write<'_>, scope: &str, name: &str, change: impl FnOnce(&mut State)) {
    let Some(mut state) = records::state(&db.state(), scope, name) else {
        return;
    };
    change(&mut state);
    records::keep_state(db, scope, name, &state);
}

/// Add `run` to the trigger's history, with what a queued run waits to
/// launch: its ID. Drop the oldest runs beyond [`HISTORY`], but keep those
/// that wait to launch or launch, and the last started one.
pub fn record(
    db: &Write<'_>,
    scope: &str,
    name: &str,
    run: &TriggerRun,
    waiting: Option<&Waiting>,
) -> i64 {
    let id = records::add_run(db, scope, name, run, waiting);
    for id in history::pruned(&records::runs(&db.state(), scope, name)) {
        records::forget_run(db, id);
    }
    id
}

/// The trigger's runs that launch, which a restart or a failed record
/// left so.
pub fn launching(state: &shoal_store::State, scope: &str, name: &str) -> Vec<Launching> {
    records::launching(state, scope, name)
}

/// Record that the run `id` launches `launch`, before it does.
pub fn begin_launch(db: &Write<'_>, id: i64, launch: &FiringLaunch) {
    records::begin_launch(db, id, &launch.firing, &launch.waiting);
}

pub fn last_run(state: &shoal_store::State, scope: &str, name: &str) -> Option<TriggerRun> {
    records::last_run(state, scope, name).map(|(_, run)| run)
}

/// The trigger's newest started run that launched something, by its ID,
/// with what it launched.
pub fn last_started(state: &shoal_store::State, scope: &str, name: &str) -> Option<(i64, Started)> {
    history::last_started(&records::runs(state, scope, name))
}

/// Record that the run `id`, whose launch waited in the agent queue,
/// opened `space`.
pub fn opened(db: &Write<'_>, id: i64, space: &SpaceId) {
    records::amend_run(db, id, |run| run.space_id = Some(space.clone()));
}

pub fn queued(state: &shoal_store::State, scope: &str, name: &str) -> Option<Queued> {
    let (id, run, waiting) = records::first_queued(state, scope, name)?;
    let waits_for = Started::of(run.space_id, run.queue_entry)?;
    Some(Queued {
        id,
        waits_for,
        waiting,
    })
}

/// Record how the queued or launching run `id` ended, as `run` did:
/// started, with what it launched, queued, with what it waits to launch,
/// or failed for its reason. The run as it is now kept, unless it is gone.
pub fn settle(
    db: &Write<'_>,
    id: i64,
    run: &TriggerRun,
    waiting: Option<&Waiting>,
) -> Option<TriggerRun> {
    records::settle_run(db, id, run, waiting)
}

/// Whether a run the trigger started within its window had `key`; keys
/// whose window ended are forgotten.
pub fn key_is_live(db: &Write<'_>, scope: &str, name: &str, key: &str, now: UnixTime) -> bool {
    let kept = records::keys(&db.state());
    for expired in keys::expired(&kept, now) {
        records::forget_key(db, expired);
    }
    keys::is_live(&kept, (scope, name, key), now)
}

/// Keep `key` of a run the trigger started until `expires_at`.
pub fn keep_key(db: &Write<'_>, scope: &str, name: &str, key: &str, expires_at: UnixTime) {
    records::keep_key(db, scope, name, key, expires_at);
}

/// The spaces the trigger last started for each subject, by the subject's
/// key.
pub fn subjects(state: &shoal_store::State, scope: &str, name: &str) -> Vec<(String, SpaceId)> {
    records::subjects(state, scope, name)
}

/// Keep `space` as the one the trigger started for the subject `subject`,
/// in place of an earlier one.
pub fn keep_subject(db: &Write<'_>, scope: &str, name: &str, subject: &str, space: &SpaceId) {
    records::keep_subject(db, scope, name, subject, space);
}

/// Forget each of `ended`, a subject with the space the trigger started
/// for it, which ended, while the trigger still keeps that space for it.
pub fn forget_subjects(db: &Write<'_>, scope: &str, name: &str, ended: &[(String, SpaceId)]) {
    for kept in records::subjects(&db.state(), scope, name) {
        if ended.contains(&kept) {
            records::forget_subject(db, scope, name, &kept.0);
        }
    }
}

/// Forget the runtime state of the triggers of the repository `id`, which
/// goes.
pub fn forget_repository(db: &Write<'_>, id: &RepositoryId) -> Result<()> {
    records::forget_scope(db, id.as_str());
    crate::triggers::unowned::clock::forget_scope(db, id.as_str());
    consumptions::forget_scope(db, id.as_str());
    Ok(())
}

pub(crate) mod consumptions;
mod history;
mod keys;
pub(crate) mod records;
#[cfg(test)]
mod tests;
