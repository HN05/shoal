use crate::kind_references::{self, OfSpace};
use shoal_store::kinds::Reference;
use shoal_store::{Key, State, Write};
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OomKills {
    pub kills: u32,
    pub killed_at: UnixTime,
}

impl OomKills {
    /// A stop's recovery record can name a kill the store has yet to count, as
    /// when the OOM killer ended the agent while its wrapper could not reach
    /// the daemon. Being the first, it waits out no backoff.
    pub fn uncounted(at: UnixTime) -> Self {
        Self {
            kills: 1,
            killed_at: at,
        }
    }

    pub fn restores_after(self) -> UnixTime {
        self.killed_at + backoff(self.kills)
    }

    pub fn backoff_hold(self, now: UnixTime) -> Option<HeldBy> {
        let until = self.restores_after();
        (now < until).then_some(HeldBy::OomBackoff {
            kills: self.kills,
            until,
        })
    }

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

fn backoff(kills: u32) -> Duration {
    match kills {
        0 | 1 => Duration::ZERO,
        kills => shoal_retry::delay_before(restore_delays(), kills - 1),
    }
}

fn restore_delays() -> ExponentialBuilder {
    ExponentialBuilder::new()
        .with_min_delay(Duration::from_secs(5 * 60))
        .with_max_delay(Duration::from_secs(2 * 60 * 60))
}

shoal_store::stored_record! {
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

#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredKills {
    space_id: SpaceId,
    kills: u32,
    killed_at: UnixTime,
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

fn counted(last: Option<&StoredKills>, execution: &ExecutionId) -> Option<u32> {
    match last {
        Some(last) if last.execution == *execution => None,
        Some(last) => Some(last.kills + 1),
        None => Some(1),
    }
}

fn last<'s>(state: &'s State, id: &SpaceId) -> Option<&'s StoredKills> {
    state.get::<KillKind>(&Key::new(id.as_str()))
}

pub fn get(state: &State, id: &SpaceId) -> Option<OomKills> {
    last(state, id).map(StoredKills::oom_kills)
}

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
    /// A failure to count is only logged, as it must not fail the agent's stop.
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

    pub fn counted_oom_kills(&self, id: &SpaceId) -> Option<OomKills> {
        get(&self.store.state(), id)
    }

    pub async fn oom_kills(
        &self,
        id: &SpaceId,
        execution: &ExecutionId,
    ) -> Result<Option<OomKills>> {
        self.count_recorded_oom_kill(id, execution).await?;
        Ok(self.counted_oom_kills(id))
    }

    /// A restore consumes that record, and a later kill before a finished turn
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
