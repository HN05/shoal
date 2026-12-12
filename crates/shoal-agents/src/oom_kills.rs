//! The OOM kills of each space's agent since it last finished a turn, which
//! make its restores wait for memory to recover and back off as they repeat.
use crate::kind_references::{self, OfSpace};
use shoal_store::among::Among;
use shoal_store::kinds::Reference;
use shoal_store::{Key, State, Write};
use std::collections::HashMap;
use std::time::Duration;

use anyhow::Result;
use backon::ExponentialBuilder;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;

use crate::execution::recovery;
use crate::model::{Asleep, HeldBy, OomBackoff};
use crate::state::AgentState;
use crate::time::UnixTime;
use shoal_protocol::agent_ends::EndCause;

/// The OOM kills of a space's agent since it last finished a turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OomKills {
    pub kills: u32,
    pub killed_at: UnixTime,
}

impl OomKills {
    /// The one kill a stop's recovery record names that the store has yet to
    /// count, as when the OOM killer ended the agent while its wrapper could
    /// not reach the daemon, read `at`. Being the first, it waits out no
    /// backoff.
    pub fn uncounted(at: UnixTime) -> Self {
        Self {
            kills: 1,
            killed_at: at,
        }
    }

    /// When its restore may start: at once after the first kill, then after
    /// a delay that doubles with each kill before a finished turn.
    pub fn restores_after(self) -> UnixTime {
        self.killed_at + backoff(self.kills)
    }

    /// What holds its restore at `now`: its backoff, while that lasts.
    pub fn backoff_hold(self, now: UnixTime) -> Option<HeldBy> {
        let until = self.restores_after();
        (now < until).then_some(HeldBy::OomBackoff {
            kills: self.kills,
            until,
        })
    }

    /// `asleep` as these kills make it at `now`: named by its kills, and
    /// waking after its backoff while that lasts.
    pub fn asleep(self, asleep: Asleep, now: UnixTime) -> Asleep {
        let restores_after = self.restores_after();
        let oom = OomBackoff {
            kills: self.kills,
            until: (now < restores_after).then_some(restores_after),
        };
        Asleep {
            oom_kills: Some(oom),
            ..asleep
        }
    }
}

/// How long the restore after the `kills`th kill waits: none after the
/// first, then the delays of [`restore_delays`].
fn backoff(kills: u32) -> Duration {
    match kills {
        0 | 1 => Duration::ZERO,
        kills => shoal_retry::delay_before(restore_delays(), kills - 1),
    }
}

/// The waits before restoring an agent that the OOM killer kept killing.
fn restore_delays() -> ExponentialBuilder {
    ExponentialBuilder::new()
        .with_min_delay(Duration::from_secs(5 * 60))
        .with_max_delay(Duration::from_secs(2 * 60 * 60))
}

shoal_store::stored_record! {
    /// The OOM kills counted of a space's agent, with the last, which go
    /// with the space.
    pub(crate) KillKind(StoredKills) kind agent_oom_kills {
        const REFERENCES: &'static [Reference<StoredKills>] = &[kind_references::space()];

        fn key(kills: &StoredKills) -> Key {
            Key::new(kills.space_id.as_str())
        }

        fn space(kills: &StoredKills) -> Option<SpaceId> {
            Some(kills.space_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = KillWriter;
    samples = vec![StoredKills {
        space_id: SpaceId::from("space-0"),
        kills: 2,
        killed_at: UnixTime::from_seconds(1_795_721_037),
        execution: "agent".into(),
    }];
}

/// The record of a space's OOM kills: how many, and the last.
#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredKills {
    space_id: SpaceId,
    kills: u32,
    killed_at: UnixTime,
    /// The execution the last ended.
    execution: ExecutionId,
}

impl OfSpace for StoredKills {
    fn space_id(&self) -> &SpaceId {
        &self.space_id
    }
}

impl StoredKills {
    fn oom_kills(&self) -> OomKills {
        OomKills {
            kills: self.kills,
            killed_at: self.killed_at,
        }
    }
}

/// Count the OOM kill that ended `execution`, the agent of the space `id`, at
/// `at`, unless it was the last kill counted. Returns whether it counted it.
pub fn record(tx: &Write<'_>, id: &SpaceId, execution: &ExecutionId, at: UnixTime) -> bool {
    let state = tx.state();
    let Some(kills) = counted(last(&state, id), execution) else {
        return false;
    };
    let kills = StoredKills {
        space_id: id.clone(),
        kills,
        killed_at: at,
        execution: execution.clone(),
    };
    tx.put(&KillWriter::new(), kills);
    true
}

/// The kills counted once the kill that ended `execution` counts, after
/// those `last` counted; none when it ended the same execution, which a
/// kill counts once.
fn counted(last: Option<&StoredKills>, execution: &ExecutionId) -> Option<u32> {
    match last {
        Some(last) if last.execution == *execution => None,
        Some(last) => Some(last.kills + 1),
        None => Some(1),
    }
}

/// The kills counted of the agent of the space `id`.
fn last<'s>(state: &'s State, id: &SpaceId) -> Option<&'s StoredKills> {
    state.get::<KillKind>(&Key::new(id.as_str()))
}

/// The OOM kills of the agent of the space `id` since it last finished a
/// turn, if any.
pub fn get(state: &State, id: &SpaceId) -> Option<OomKills> {
    last(state, id).map(StoredKills::oom_kills)
}

/// What [`get`] gives of each space `among` covers whose agent has kills.
pub fn among(state: &State, among: &Among) -> HashMap<SpaceId, OomKills> {
    (among.ids().iter())
        .filter_map(|id| Some((id.clone(), get(state, id)?)))
        .collect()
}

/// Forget the kills of the agent of the space `id` once it finished a turn,
/// going from `previous`, working, to `state`, idle, without the turn
/// failing.
pub fn follow_state(
    tx: &Write<'_>,
    id: &SpaceId,
    previous: Option<AgentState>,
    state: AgentState,
    failed: bool,
) {
    if previous == Some(AgentState::Working) && state == AgentState::Idle && !failed {
        tx.remove(&KillWriter::new(), &Key::new(id.as_str()));
    }
}

impl crate::Agents {
    /// Count the OOM kill that ended `execution`, the agent of the space
    /// `id`, now, and withdraw the healthy readings taken before it; a
    /// failure to count is logged, as it must not fail the agent's stop.
    pub async fn count_oom_kill(&self, id: &SpaceId, execution: &ExecutionId) {
        self.overload_recovery.reset();
        let (space, execution) = (id.to_owned(), execution.to_owned());
        let counted = (self.store)
            .write(move |tx| Ok(record(tx, &space, &execution, UnixTime::now())))
            .await;
        if let Err(error) = counted {
            crate::log!("OOM kill of the agent of {id} not counted: {error:#}");
        }
    }

    /// The OOM kills of the agent of the space `id` the store counted since
    /// it last finished a turn, if any.
    pub fn counted_oom_kills(&self, id: &SpaceId) -> Option<OomKills> {
        get(&self.store.state(), id)
    }

    /// The OOM kills the restore of `execution` in the space `id` counts:
    /// those since the agent last finished a turn, the one its recovery
    /// record names among them.
    pub async fn oom_kills(
        &self,
        id: &SpaceId,
        execution: &ExecutionId,
    ) -> Result<Option<OomKills>> {
        self.count_recorded_oom_kill(id, execution).await?;
        Ok(self.counted_oom_kills(id))
    }

    /// Count the OOM kill the recovery record of `execution` in the space
    /// `id` names, as a reported kill counts, unless it was counted. A
    /// restore consumes that record, and a later kill before a finished turn
    /// must still back off.
    pub async fn count_recorded_oom_kill(
        &self,
        id: &SpaceId,
        execution: &ExecutionId,
    ) -> Result<()> {
        let (space, ended) = (id.to_owned(), execution.to_owned());
        let new = (self.store)
            .write(move |tx| count_saved_kill(tx, &space, &ended))
            .await?;
        if new {
            self.overload_recovery.reset();
        }
        Ok(())
    }
}

/// Count the OOM kill that what `execution` saved in `space` names, unless
/// it was counted, returning whether it counted one.
pub(crate) fn count_saved_kill(
    tx: &Write<'_>,
    space: &SpaceId,
    execution: &ExecutionId,
) -> Result<bool> {
    let saved = crate::saved_agents::rows::of_execution_in(&tx.state(), space, execution);
    let killed = saved.is_some_and(|entry| match entry.value {
        recovery::SavedValue::Stopped(record) => record.cause == Some(EndCause::OomKill),
        _ => false,
    });
    match killed {
        true => Ok(record(tx, space, execution, UnixTime::now())),
        false => Ok(false),
    }
}

#[cfg(test)]
mod tests;
