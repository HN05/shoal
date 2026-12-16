//! The sleep `shoal sleep` sets. `docs/design/agent-lifecycle.md` says what it
//! ends and what wakes the agent.
use crate::kind_references::{self, OfSpace};
use anyhow::{Result, ensure};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_store::kinds::Reference;
use shoal_store::{Key, State, Write};

use crate::{
    Agents,
    daemon::Daemon,
    follow_ups::FollowUps,
    state::{AgentState, Sleep},
    time::UnixTime,
    wake_timers,
};
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_protocol::{
    sleep::{Slept, WakeTimer},
    space_names::SpaceSelector,
};

shoal_store::stored_record! {
    /// How long a space's agent sleeps, which goes with the space.
    pub(crate) SleepKind(StoredSleep) kind space_sleep {
        const REFERENCES: &'static [Reference<StoredSleep>] = &[kind_references::space()];

        fn key(sleep: &StoredSleep) -> Key {
            Key::new(sleep.space_id.as_str())
        }

        fn space(sleep: &StoredSleep) -> Option<SpaceId> {
            Some(sleep.space_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = SleepWriter;
    samples = vec![
        StoredSleep { space_id: SpaceId::from("space-0"), sleep: Sleep::Turn },
        StoredSleep { space_id: SpaceId::from("space-1"), sleep: Sleep::Permanent },
        StoredSleep { space_id: SpaceId::from("space-2"), sleep: Sleep::Manual },
    ];
}

/// A space's sleep.
#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredSleep {
    space_id: SpaceId,
    sleep: Sleep,
}

impl OfSpace for StoredSleep {
    fn space_id(&self) -> &SpaceId {
        &self.space_id
    }
}

/// How long the agent of the space `id` sleeps.
pub fn current(state: &State, id: &SpaceId) -> Option<Sleep> {
    let sleep = state.get::<SleepKind>(&Key::new(id.as_str()))?;
    Some(sleep.sleep)
}

pub fn manual(state: &State, id: &SpaceId) -> bool {
    current(state, id) == Some(Sleep::Manual)
}

/// Record that the agent of the space `id` sleeps as `sleep` says, or
/// wakes with none.
fn set(tx: &Write<'_>, id: &SpaceId, sleep: Option<Sleep>) {
    let writer = SleepWriter::new();
    match sleep {
        Some(sleep) => {
            let space_id = id.clone();
            tx.put(&writer, StoredSleep { space_id, sleep });
        }
        None => {
            tx.remove(&writer, &Key::new(id.as_str()));
        }
    }
}

/// End the sleep that lasts until the next turn of the agent of the space
/// `id`, in the transaction that records its state going from `previous`
/// to `state`: a turn starts when an agent that was idle, or had reported
/// nothing, works.
pub fn follow_state(tx: &Write<'_>, id: &SpaceId, previous: Option<AgentState>, state: AgentState) {
    let starts_turn = state == AgentState::Working
        && previous.is_none_or(|previous| previous == AgentState::Idle);
    if starts_turn && current(&tx.state(), id) == Some(Sleep::Turn) {
        set(tx, id, None);
    }
}

/// Refuse a timer without a sleep, since waking the agent cancels its
/// timer, and a timer's message an agent message could not carry.
fn check(sleep: Option<Sleep>, timer: Option<&WakeTimer>) -> Result<()> {
    ensure!(
        sleep.is_some() || timer.is_none(),
        "a timer comes with a sleep; waking the agent cancels its timer"
    );
    if let Some(message) = timer.and_then(|timer| timer.message.as_deref()) {
        crate::validate::agent_message(message)?;
    }
    Ok(())
}

#[derive(Debug, PartialEq)]
enum Release {
    None,
    CheckUpdates,
    Wake,
}

fn release(
    number: SpaceNumber,
    previous: Option<Sleep>,
    requested: Option<Sleep>,
    timer_set: bool,
) -> Result<Release> {
    match (previous, requested) {
        (Some(Sleep::Manual), None) => Ok(Release::CheckUpdates),
        (Some(Sleep::Manual), Some(Sleep::Turn | Sleep::Permanent)) => {
            anyhow::bail!(
                "manual sleep is active. Run shoal sleep {} --undo before changing modes",
                shoal_selectors::Selector::from(number)
            )
        }
        (None, None) if !timer_set => Ok(Release::None),
        (_, None) => Ok(Release::Wake),
        (_, Some(_)) => Ok(Release::None),
    }
}

fn record(
    tx: &Write<'_>,
    number: SpaceNumber,
    id: &SpaceId,
    sleep: Option<Sleep>,
    timer: Option<WakeTimer>,
) -> Result<(Option<Sleep>, Option<UnixTime>, FollowUps)> {
    let release = release(
        number,
        current(&tx.state(), id),
        sleep,
        wake_timers::due_at(&tx.state(), id).is_some(),
    )?;
    set(tx, id, sleep);
    let follow_ups = match (sleep, timer) {
        (None, _) => {
            wake_timers::cancel(tx, id);
            FollowUps::default()
        }
        (Some(_), Some(timer)) => wake_timers::set(tx, id, &timer),
        (Some(_), None) => FollowUps::default(),
    };
    let follow_ups = match release {
        Release::CheckUpdates => {
            follow_ups.and(FollowUps::wake(shoal_daemon_base::signals::Wake::Messages))
        }
        Release::Wake => {
            crate::queue::asleep::wake(tx, id)?;
            follow_ups
        }
        Release::None => follow_ups,
    };
    // A sleeping agent leaves its slot, and a woken one may take one.
    let follow_ups = follow_ups.and(FollowUps::wake_queue());
    let state = tx.state();
    Ok((
        current(&state, id),
        wake_timers::due_at(&state, id),
        follow_ups,
    ))
}

impl Agents {
    pub async fn request_sleep(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        sleep: Option<Sleep>,
        timer: Option<WakeTimer>,
        interrupt: bool,
    ) -> Result<Slept> {
        ensure!(
            !interrupt || sleep == Some(Sleep::Manual),
            "interrupt requires manual sleep"
        );
        let slept = self.sleep(daemon, selector, sleep, timer).await?;
        if interrupt {
            let interrupted = self.interrupt_turns(daemon, selector, None).await?;
            for turn in interrupted.turns {
                if let Some(error) = turn.error {
                    anyhow::bail!(
                        "manual sleep is active but Shoal could not interrupt {}: {error}",
                        turn.agent
                    );
                }
            }
        }
        Ok(slept)
    }

    pub async fn sleep(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        sleep: Option<Sleep>,
        timer: Option<WakeTimer>,
    ) -> Result<Slept> {
        check(sleep, timer.as_ref())?;
        let space = daemon.spaces().space(selector).await?;
        let idle_wake_minutes = self.idle_wake_minutes(daemon, &space).await?;
        let id = space.id.to_owned();
        let (sleep, wake_at, follow_ups) = (self.store)
            .write(move |tx| record(tx, space.number, &id, sleep, timer))
            .await?;
        self.follow_up(daemon, follow_ups).await;
        Ok(Slept {
            space: space.name.to_owned(),
            number: space.number,
            sleep,
            wake_at,
            idle_wake_minutes,
        })
    }
}

#[cfg(test)]
mod tests;
