use crate::Spaces;
use crate::daemon::Daemon;
use crate::model::EventCause;
use anyhow::{Result, ensure};
use backon::ExponentialBuilder;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_store::kinds::{OnRemove, Reference};
use shoal_store::{Key, Read, State, Write};
use std::time::Duration;

use super::Removal;
use super::refused::{Refused, is_refusal};
use crate::{
    events::{self, EventKind},
    log,
    notifications::{About, AlertKind},
    process::DirectoryUsers,
    removing::Removing,
    time::UnixTime,
};

const REPORTED_AFTER_ATTEMPTS: u32 = 3;

shoal_store::stored_record! {
    pub(crate) StartedKind(StartedRemoval) kind started_removals {
        const REFERENCES: &'static [Reference<StartedRemoval>] = &[Reference::kind::<shoal_store::space_records::SpaceKind>("space",
            |started| Some(Key::new(started.space_id.as_str())),
            OnRemove::Cascade,
        )];

        fn key(started: &StartedRemoval) -> Key {
            Key::new(started.space_id.as_str())
        }

        fn space(started: &StartedRemoval) -> Option<SpaceId> {
            Some(started.space_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = StartedWriter;
    samples = tests::samples();
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StartedRemoval {
    space_id: SpaceId,
    cause: EventCause,
    unused_only: bool,
    confirmed: Option<Vec<SpaceId>>,
    attempts: u32,
    attempted_at: UnixTime,
    reported: bool,
}

impl StartedRemoval {
    fn retry_at(&self) -> UnixTime {
        self.attempted_at + retry_delay(self.attempts)
    }
}

fn retries() -> ExponentialBuilder {
    ExponentialBuilder::new()
        .with_min_delay(Duration::from_secs(60))
        .with_max_delay(Duration::from_secs(60 * 60))
}

fn retry_delay(attempts: u32) -> Duration {
    shoal_retry::delay_before(retries(), attempts)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TakenBack {
    AgentStarted,
    CompletionUndone,
    ChildCreated,
    Held,
    InUse,
}

impl TakenBack {
    fn describe(self) -> &'static str {
        match self {
            TakenBack::AgentStarted => "an agent started there",
            TakenBack::CompletionUndone => "its completion was undone",
            TakenBack::ChildCreated => "a space was created below it",
            TakenBack::Held => "a hold keeps it",
            TakenBack::InUse => "processes work in its worktree",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Next {
    Wait,
    Retry,
    Abandon(TakenBack),
}

pub(super) fn decide(
    started: &StartedRemoval,
    being_removed: bool,
    taken_back: Option<TakenBack>,
    now: UnixTime,
) -> Next {
    if being_removed {
        return Next::Wait;
    }
    if let Some(taken_back) = taken_back {
        return Next::Abandon(taken_back);
    }
    if now < started.retry_at() {
        return Next::Wait;
    }
    Next::Retry
}

fn being_removed(state: &State, removing: &Removing, id: &SpaceId) -> bool {
    removing.reserved(id)
        || shoal_store::spaces::workspace_state(state, id)
            == Some(crate::state::WorkspaceState::Removing)
}

fn taken_back(db: &Read<'_>, started: &StartedRemoval) -> Result<Option<TakenBack>> {
    let id = &started.space_id;
    let held = (crate::holds::list(db.state(), id).iter())
        .any(|hold| hold.created_at >= started.attempted_at);
    let kinds = [
        EventKind::RemovalStarted,
        EventKind::Retained,
        EventKind::AgentStarted,
        EventKind::Undone,
        EventKind::ChildCreated,
    ];
    let newest = events::newest_of(db, id, &kinds)?.map(|event| event.kind());
    Ok(match newest {
        Some(EventKind::AgentStarted) => Some(TakenBack::AgentStarted),
        Some(EventKind::Undone) => Some(TakenBack::CompletionUndone),
        Some(EventKind::ChildCreated) => Some(TakenBack::ChildCreated),
        _ if held => Some(TakenBack::Held),
        _ => None,
    })
}

fn read_started(state: &State, id: &SpaceId) -> Option<StartedRemoval> {
    state.get::<StartedKind>(&Key::new(id.as_str())).cloned()
}

pub(crate) fn is_started(state: &State, id: &SpaceId) -> bool {
    read_started(state, id).is_some()
}

struct AttemptKind {
    cause: EventCause,
    unused_only: bool,
    confirmed: Option<Vec<SpaceId>>,
}

impl AttemptKind {
    fn of(removal: Removal<'_>, cause: EventCause) -> Self {
        Self {
            cause,
            unused_only: matches!(
                removal,
                Removal::Automatic { .. }
                    | Removal::Retried {
                        unused_only: true,
                        ..
                    }
            ),
            confirmed: removal.confirmed_children().map(<[SpaceId]>::to_vec),
        }
    }
}

fn begin_attempt(tx: &Write<'_>, id: &SpaceId, kind: AttemptKind, now: UnixTime) {
    let earlier = read_started(&tx.state(), id);
    let started = StartedRemoval {
        space_id: id.clone(),
        cause: kind.cause,
        unused_only: kind.unused_only,
        confirmed: kind.confirmed,
        attempts: earlier.as_ref().map_or(0, |earlier| earlier.attempts) + 1,
        attempted_at: now,
        reported: earlier.is_some_and(|earlier| earlier.reported),
    };
    tx.put(&StartedWriter::new(), started);
}

fn forget(tx: &Write<'_>, id: &SpaceId) {
    tx.remove(&StartedWriter::new(), &Key::new(id.as_str()));
}

fn report_due(tx: &Write<'_>, id: &SpaceId) -> bool {
    let Some(started) = read_started(&tx.state(), id) else {
        return false;
    };
    if started.reported || started.attempts < REPORTED_AFTER_ATTEMPTS {
        return false;
    }
    let reported = StartedRemoval {
        reported: true,
        ..started
    };
    tx.put(&StartedWriter::new(), reported);
    true
}

impl Spaces {
    /// Persisted before the attempt changes anything, so an attempt the
    /// daemon's stop cuts short is retried too.
    pub(super) async fn begin_removal_attempt(
        &self,
        id: &SpaceId,
        removal: Removal<'_>,
        cause: EventCause,
    ) -> Result<()> {
        if !removal.carried_through() || matches!(removal, Removal::Retried { .. }) {
            return Ok(());
        }
        let kind = AttemptKind::of(removal, cause);
        let id = id.clone();
        let now = UnixTime::now();
        (self.store)
            .write(move |tx| {
                begin_attempt(tx, &id, kind, now);
                Ok(())
            })
            .await
    }

    /// A refusal ends the started removal, so no retry removes what the check
    /// kept.
    pub(super) async fn end_on_refusal<T>(
        &self,
        id: &SpaceId,
        removal: Removal<'_>,
        removed: Result<T>,
    ) -> Result<T> {
        let refused = removed.as_ref().err().is_some_and(is_refusal);
        if refused && removal.carried_through() {
            let forgotten = self.store.write({
                let id = id.clone();
                move |tx| {
                    forget(tx, &id);
                    Ok(())
                }
            });
            if let Err(error) = forgotten.await {
                log!("the started removal of {id} stays after a refusal: {error:#}");
            }
        }
        removed
    }

    pub async fn removal_retry_at(&self, id: &SpaceId) -> Option<UnixTime> {
        read_started(&self.store.state(), id).map(|started| started.retry_at())
    }

    pub async fn retry_started_removals(&self, daemon: &dyn Daemon) -> Result<()> {
        let removing = self.space_removals.clone();
        let now = UnixTime::now();
        let decided = (self.store)
            .read(move |db| {
                let all: Vec<StartedRemoval> = db.state().all::<StartedKind>().cloned().collect();
                (all.into_iter())
                    .map(|started| {
                        let removed = being_removed(db.state(), &removing, &started.space_id);
                        let next = decide(&started, removed, taken_back(db, &started)?, now);
                        Ok((started, next))
                    })
                    .collect::<Result<Vec<_>>>()
            })
            .await?;
        let users = DirectoryUsers::default();
        let mut failed = Vec::new();
        for (started, next) in decided {
            let id = &started.space_id;
            let done = match next {
                Next::Wait => Ok(()),
                Next::Abandon(taken_back) => self.abandon_removal(id, taken_back).await,
                Next::Retry => self.retry_removal(daemon, &started, &users).await,
            };
            if let Err(error) = done {
                failed.push(format!("{id}: {error:#}"));
            }
        }
        ensure!(failed.is_empty(), "{}", failed.join("; "));
        Ok(())
    }

    async fn abandon_removal(&self, id: &SpaceId, taken_back: TakenBack) -> Result<()> {
        log!(
            "the removal of {id} stays undone: {}",
            taken_back.describe()
        );
        let id = id.clone();
        self.store
            .write(move |tx| {
                forget(tx, &id);
                Ok(())
            })
            .await
    }

    /// The retry goes only while the decision still holds once the space is
    /// reserved, which keeps holds and agents from it from then on.
    async fn retry_removal(
        &self,
        daemon: &dyn Daemon,
        started: &StartedRemoval,
        users: &DirectoryUsers,
    ) -> Result<()> {
        let id = &started.space_id;
        let Some(space) = self.find_space(id).await? else {
            return Ok(());
        };
        if let Some(worktree) = space.worktree() {
            if (self.file_access)
                .sweep_skips(&self.notifications, &worktree.path)
                .await
            {
                return Ok(());
            }
            if started.unused_only && !users.activity_except(&worktree.path, &[]).await?.is_empty()
            {
                return self.abandon_removal(id, TakenBack::InUse).await;
            }
        }
        // Counted before it can fail, so even a retry that fails its first
        // checks waits its delay and reaches the user.
        let counted = self.store.write({
            let id = id.clone();
            let kind = AttemptKind {
                cause: started.cause,
                unused_only: started.unused_only,
                confirmed: started.confirmed.clone(),
            };
            move |tx| {
                begin_attempt(tx, &id, kind, UnixTime::now());
                Ok(())
            }
        });
        counted.await?;
        // Against the attempt before, whose start the count just replaced.
        let before = started.clone();
        let guard = move |db: &Read<'_>| {
            ensure!(
                read_started(db.state(), &before.space_id).is_some(),
                Refused("the removal was abandoned meanwhile".into())
            );
            if let Some(taken_back) = taken_back(db, &before)? {
                let refused = format!("{}; the space stays", taken_back.describe());
                return Err(Refused(refused).into());
            }
            Ok(())
        };
        let removal = Removal::Retried {
            cause: started.cause,
            unused_only: started.unused_only,
            confirmed: started.confirmed.as_deref(),
        };
        let Err(error) = self.remove_space_guarded(daemon, id, removal, guard).await else {
            log!("removed {} on another attempt", space.name);
            return Ok(());
        };
        if is_refusal(&error) {
            log!("the removal of {} stays undone: {error:#}", space.name);
            return Ok(());
        }
        log!("another attempt to remove {} failed: {error:#}", space.name);
        let marked = self.store.write({
            let id = id.clone();
            move |tx| Ok(report_due(tx, &id))
        });
        if !marked.await? {
            return Ok(());
        }
        let message = format!("removal keeps failing: {error:#}; Shoal tries again later");
        (daemon.coordination().notify_about(
            daemon.coordination_daemon(),
            About::space(&space.name, &space.id),
            AlertKind::RemovalFailed,
            message,
        ))
        .await;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
