//! What wakes a queued restore, decided from its agent's recovery record
//! whatever carries the restore out. `docs/design/queue.md` says what each kind
//! of stop waits for.
use crate::execution::recovery::RecordExt;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::{queue_entry_ids::QueueEntryId, space_ids::SpaceId};
use shoal_protocol::agent_ends::EndCause;
use std::collections::HashSet;

use anyhow::Result;
use shoal_store::State;

use super::asleep;
use super::limits::Wake;
use crate::Agents;
use crate::daemon::Daemon;
use crate::execution::recovery;
use crate::messages::WakingUnread;
use crate::model::HeldBy;
use crate::oom_kills::OomKills;
use crate::state::QueueState;
use crate::time::UnixTime;
use shoal_protocol::space_names::SpaceSelector;

mod blocked;
pub use blocked::{BlockedRestore, BlockedStop, StillBlocked};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateCheck {
    Ready,
    Waiting,
    DiskRecovery,
    ItemsClaimed,
}

impl UpdateCheck {
    fn hold(self) -> Option<HeldBy> {
        match self {
            Self::DiskRecovery => Some(HeldBy::DiskRecovery),
            Self::ItemsClaimed => Some(HeldBy::ItemsClaimed),
            Self::Ready | Self::Waiting => None,
        }
    }
}

/// What admitted a restore.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grant {
    /// Healthy readings, holding the recovery epoch a stop, reload or unsafe
    /// reading before the agent starts advances.
    Recovery(u64),
    /// An update for the agent.
    Update,
    /// Its turn in the agent queue, or `shoal queue start`.
    Queue,
}

/// A restore entry with the execution of its agent.
struct RestoreRow {
    id: QueueEntryId,
    execution: ExecutionId,
}

/// Every restore entry of the queue that waits for an update when its
/// agent stopped between turns: one Shoal queued on its own, for a waiting
/// wrapper or for the daemon to start.
fn restore_rows(state: &State) -> Vec<RestoreRow> {
    (super::store::restores(state).into_iter())
        .filter(|queued| queued.restore.automatic)
        .map(|queued| RestoreRow {
            id: queued.id,
            execution: queued.execution,
        })
        .collect()
}

/// A restore of the workspace that waits in the queue.
struct QueuedRestore {
    execution: ExecutionId,
    /// Whether the daemon starts it, rather than a waiting wrapper.
    started_here: bool,
    /// Whether Shoal queued it on its own.
    automatic: bool,
}

/// The workspace's restores that wait in the queue.
fn queued_restores(state: &State, workspace_id: &SpaceId) -> Vec<QueuedRestore> {
    (super::store::restores(state).into_iter())
        .filter(|queued| queued.space == *workspace_id && queued.state == QueueState::Queued)
        .map(|queued| QueuedRestore {
            execution: queued.execution,
            started_here: queued.restore.env.is_some(),
            automatic: queued.restore.automatic,
        })
        .collect()
}

/// Why Shoal stopped an agent, as its recovery record says, which decides
/// what the agent's restore waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stopped {
    /// Its space was blocked: the restore waits until nothing blocks it or
    /// an alert wakes the agent, as [`BlockedRestore`] decides.
    Blocked,
    /// Between turns: the restore waits for an update or a message.
    BetweenTurns,
    /// Mid-turn for load or free disk space: the restore waits for healthy
    /// readings.
    ForLoad,
    /// Mid-turn otherwise, such as by a signal or a shutdown, or with no
    /// readable record: the restore waits for a free slot.
    MidTurn,
}

impl Stopped {
    fn of(record: Option<&recovery::Record>) -> Self {
        match record {
            Some(record) if record.cause == Some(EndCause::Blocked) => Self::Blocked,
            Some(record) if record.between_turns() => Self::BetweenTurns,
            Some(record) if record.for_load => Self::ForLoad,
            Some(_) | None => Self::MidTurn,
        }
    }
}

impl Agents {
    /// The executions of the workspace whose agent, stopped between turns with
    /// every process, waits in the queue for an update while none is recorded
    /// for it and neither a timer nor a turn retry will wake it. Disk space may
    /// still hold back one that has an update, which has work all the same. An
    /// agent stopped because its space is blocked is not idle.
    pub async fn idle_restores(
        &self,
        daemon: &dyn Daemon,
        workspace_id: &SpaceId,
    ) -> Result<HashSet<ExecutionId>> {
        let state = self.store.state();
        let mut queued = queued_restores(&state, workspace_id);
        queued.retain(|restore| stopped_in(&state, &restore.execution) == Stopped::BetweenTurns);
        let carriers = self.carriers();
        let mut idle: HashSet<ExecutionId> = (queued.into_iter())
            .filter(|restore| {
                restore.automatic
                    && carriers
                        .of(restore.started_here, &restore.execution)
                        .is_some()
            })
            .map(|restore| restore.execution)
            .collect();
        if !idle.is_empty()
            && (daemon.links().agent_updates_recorded(workspace_id).await?
                || self.wake_timer_set(workspace_id)
                || self.waiting_turn_retry(workspace_id).await?.is_some())
        {
            idle.clear();
        }
        Ok(idle)
    }

    /// The IDs of the restore entries that wait for an update, whose agent
    /// stopped between turns.
    pub async fn restores_waiting_for_updates(&self) -> Result<HashSet<QueueEntryId>> {
        let state = self.store.state();
        Ok((restore_rows(&state).into_iter())
            .filter(|row| stopped_in(&state, &row.execution) == Stopped::BetweenTurns)
            .map(|row| row.id)
            .collect())
    }

    /// What held back the restore of the asleep agent of the space `id` at
    /// the last admission pass, once what wakes it has come.
    pub async fn asleep_hold(&self, daemon: &dyn Daemon, id: &SpaceId) -> Result<Option<HeldBy>> {
        let state = self.store.state();
        let restore = asleep::restore(&state, id);
        let Some((entry, execution)) = restore else {
            return Ok(None);
        };
        if stopped_in(&state, &execution) == Stopped::BetweenTurns {
            return Ok(self.agent_queue.update_hold(&entry));
        }
        let wake = self.restore_wake(daemon, id, &execution, true).await?;
        let recovered = self.overload_recovery.published().is_some();
        Ok(wake
            .has_come(recovered)
            .then(|| self.agent_queue.held_back(&entry))
            .flatten())
    }

    /// What the queued restore of `execution` in the space `id` waits for,
    /// whatever carries it out: a slot once `shoal resume` asked for it,
    /// otherwise what its recovery record says. An update is due only once free
    /// disk space has recovered, since disk protection stops agents that start
    /// below it.
    pub async fn restore_wake(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        execution: &ExecutionId,
        automatic: bool,
    ) -> Result<Wake> {
        Ok(self.checked_wake(daemon, id, execution, automatic).await?.0)
    }

    pub(super) async fn checked_wake(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        execution: &ExecutionId,
        automatic: bool,
    ) -> Result<(Wake, Option<HeldBy>)> {
        if crate::idle_wakes::sleep::manual(&self.store.state(), id) {
            return Ok((Wake::Update { due: false }, None));
        }
        if !automatic {
            return Ok((Wake::Slot, None));
        }
        let record = super::stopped::saved_record(&self.store.state(), execution);
        let stopped = Stopped::of(record.as_ref());
        if stopped != Stopped::Blocked
            && self.launch_blocked(&self.store.state(), id)
            && self.waking_alerts(id).await? != WakingUnread::Alerts
        {
            return Ok((Wake::Update { due: false }, None));
        }
        if let Some(kills) = self.oom_kills(id, execution).await? {
            return self.oom_restore_wake(daemon, id, stopped, kills).await;
        }
        match stopped {
            Stopped::ForLoad => Ok((Wake::Recovery { keeps_slot: true }, None)),
            Stopped::MidTurn => Ok((Wake::Slot, None)),
            Stopped::Blocked | Stopped::BetweenTurns => {
                let check = self.check_restore_update(daemon, id, stopped).await?;
                let cause = record.and_then(|record| record.cause);
                let wake = self
                    .update_wake(id, cause, check == UpdateCheck::Ready)
                    .await?;
                Ok((wake, check.hold()))
            }
        }
    }

    async fn update_wake(&self, id: &SpaceId, cause: Option<EndCause>, due: bool) -> Result<Wake> {
        if due && cause == Some(EndCause::IdleSleep) && self.receives_merge_update(id).await? {
            return Ok(Wake::Merge);
        }
        Ok(Wake::Update { due })
    }

    async fn receives_merge_update(&self, id: &SpaceId) -> Result<bool> {
        let own = self.own_agents().await?;
        let records = self.records.clone();
        let id = id.to_owned();
        self.store
            .read(move |db| records.links().receives_merge_update(db, &id, &own))
            .await
    }

    /// Whether healthy readings admit the restore of `execution` in the
    /// space `id`: its agent stopped mid-turn for load or free disk space, or
    /// the OOM killer ended it while recovery is enabled.
    pub async fn restores_on_recovery(
        &self,
        id: &SpaceId,
        execution: &ExecutionId,
    ) -> Result<bool> {
        if self.stopped_as(execution).await? == Stopped::ForLoad {
            return Ok(true);
        }
        let readings = self.config.current().machine.overload.recovery.enabled;
        Ok(readings && self.oom_kills(id, execution).await?.is_some())
    }

    async fn oom_restore_wake(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        stopped: Stopped,
        kills: OomKills,
    ) -> Result<(Wake, Option<HeldBy>)> {
        if let Some(backoff) = kills.backoff_hold(UnixTime::now()) {
            return Ok((Wake::Update { due: false }, Some(backoff)));
        }
        let readings = self.config.current().machine.overload.recovery.enabled;
        match stopped {
            Stopped::Blocked | Stopped::BetweenTurns => {
                let check = self.check_restore_update(daemon, id, stopped).await?;
                let due = check == UpdateCheck::Ready;
                let wake = match readings && due {
                    true => Wake::Recovery { keeps_slot: false },
                    false => Wake::Update { due },
                };
                Ok((wake, check.hold()))
            }
            Stopped::ForLoad | Stopped::MidTurn if readings => {
                Ok((Wake::Recovery { keeps_slot: true }, None))
            }
            Stopped::ForLoad | Stopped::MidTurn => Ok((Wake::Slot, None)),
        }
    }

    /// Whether the restore of `execution`, stopped between turns in
    /// `workspace_id`, is due by its record, and free disk space allows it:
    /// a blocked stop's as [`Self::restore_of_blocked`] decides, any other's
    /// once an update or a waking alert waits.
    pub async fn restore_due(
        &self,
        daemon: &dyn Daemon,
        workspace_id: &SpaceId,
        execution: &ExecutionId,
    ) -> Result<bool> {
        let stopped = self.stopped_as(execution).await?;
        Ok(self
            .check_restore_update(daemon, workspace_id, stopped)
            .await?
            == UpdateCheck::Ready)
    }

    async fn check_restore_update(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        stopped: Stopped,
    ) -> Result<UpdateCheck> {
        if crate::idle_wakes::sleep::manual(&self.store.state(), id) {
            return Ok(UpdateCheck::Waiting);
        }
        if !self.restore_disk_ready() {
            return Ok(UpdateCheck::DiskRecovery);
        }
        if stopped == Stopped::Blocked {
            return Ok(if self.restore_of_blocked(daemon, id).await?.due() {
                UpdateCheck::Ready
            } else {
                UpdateCheck::Waiting
            });
        }
        daemon.links().check_updates(&SpaceSelector::id(id)).await
    }

    /// What the restore of an agent stopped because the space `id` was
    /// blocked waits for, by whether the space is still blocked and whether
    /// an alert that wakes the agent is unread, besides Shoal's notices that
    /// answer nothing.
    pub async fn restore_of_blocked(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
    ) -> Result<BlockedRestore> {
        let blocked = daemon.completions().space_blocked(id).await?;
        let waking = self.waking_alerts(id).await?;
        Ok(BlockedRestore::decide(
            blocked,
            waking == WakingUnread::Alerts,
        ))
    }

    /// Which unread alerts that wake the agent of the space `id` wait for it
    /// now. A turn retry that waits out a rate limit holds them back, as it
    /// holds back any wake.
    pub(crate) async fn waking_alerts(&self, id: &SpaceId) -> Result<WakingUnread> {
        if self.wakes_held(id).await? {
            return Ok(WakingUnread::Nothing);
        }
        Ok(crate::messages::waking_unread(&self.store.state(), id))
    }

    /// Whether an alert restores the agent stopped as `execution` while
    /// the space `id` is still blocked.
    pub async fn restore_alerted(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        execution: &ExecutionId,
    ) -> Result<bool> {
        Ok(self.restore_waits_for_unblock(execution).await?
            && self.restore_of_blocked(daemon, id).await? == BlockedRestore::Alerted)
    }

    /// Whether disk space allows a restore an update woke: with disk
    /// protection on, the latest reading found the cleanup threshold free.
    fn restore_disk_ready(&self) -> bool {
        !self.config.current().machine.overload.disk.enabled || self.config.disk_space_recovered()
    }

    /// Why Shoal stopped the agent of `execution`, as its recovery record
    /// says, in a workspace or a chat alike.
    pub async fn stopped_as(&self, execution: &ExecutionId) -> Result<Stopped> {
        Ok(stopped_in(&self.store.state(), execution))
    }

    /// Whether the recovery record of `execution` says Shoal stopped it
    /// because its space was blocked, so its restore waits as
    /// [`Self::restore_of_blocked`] decides.
    pub async fn restore_waits_for_unblock(&self, execution: &ExecutionId) -> Result<bool> {
        Ok(self.stopped_as(execution).await? == Stopped::Blocked)
    }
}

/// Why Shoal stopped the agent of `execution`, as the record `state` keeps
/// of it says.
pub fn stopped_in(state: &State, execution: &ExecutionId) -> Stopped {
    Stopped::of(super::stopped::saved_record(state, execution).as_ref())
}
