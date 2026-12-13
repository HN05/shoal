//! The timer `shoal sleep --for` or `--until` sets for a space, which sends the
//! space's agent its message when due. `docs/design/agent-lifecycle.md` says
//! how long it lasts.
use crate::kind_references::{self, OfSpace};
use shoal_store::kinds::Reference;
use shoal_store::{Key, State, Write};
use std::{sync::Arc, time::Duration};

use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_daemon_base::signals::Wake;

use crate::time::UnixTime;
use crate::{Agents, daemon::Records, follow_ups::FollowUps, log, messages};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::sleep::WakeTimer;

/// The longest the loop waits before reading the clock again, so a timer
/// fires on time after the machine slept, which pauses the waits' clock.
const MAX_WAIT: Duration = Duration::from_secs(60);

/// How long a timer whose message could not be queued waits to fire again.
const RETRY_DELAY: Duration = Duration::from_secs(60);

shoal_store::stored_record! {
    /// When a space's timer fires, and the message it sends then. It goes
    /// with the space.
    pub(crate) TimerKind(StoredTimer) kind space_wake_timers {
        const REFERENCES: &'static [Reference<StoredTimer>] = &[kind_references::space()];

        fn key(timer: &StoredTimer) -> Key {
            Key::new(timer.space_id.as_str())
        }

        fn space(timer: &StoredTimer) -> Option<SpaceId> {
            Some(timer.space_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = TimerWriter;
    samples = vec![
        StoredTimer {
            space_id: SpaceId::from("space-0"),
            due_at: UnixTime::from_seconds(1_795_721_037),
            message: Some("Check whether CI finished".into()),
        },
        StoredTimer {
            space_id: SpaceId::from("space-1"),
            due_at: UnixTime::from_seconds(1_795_721_037),
            message: None,
        },
    ];
}

/// A space's timer.
#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredTimer {
    space_id: SpaceId,
    due_at: UnixTime,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    message: Option<String>,
}

impl OfSpace for StoredTimer {
    fn space_id(&self) -> &SpaceId {
        &self.space_id
    }
}

/// Give the space `id` `timer`, replacing the one it had; the timers' loop
/// then reads when it fires.
pub fn set(tx: &Write<'_>, id: &SpaceId, timer: &WakeTimer) -> FollowUps {
    let timer = StoredTimer {
        space_id: id.clone(),
        due_at: timer.at,
        message: timer.message.clone(),
    };
    tx.put(&TimerWriter::new(), timer);
    FollowUps::wake(Wake::WakeTimers)
}

/// Cancel the timer of the space `id`, if it has one.
pub fn cancel(tx: &Write<'_>, id: &SpaceId) {
    tx.remove(&TimerWriter::new(), &Key::new(id.as_str()));
}

/// The timer of the space `id`, if it has one.
fn timer<'s>(state: &'s State, id: &SpaceId) -> Option<&'s StoredTimer> {
    state.get::<TimerKind>(&Key::new(id.as_str()))
}

/// When the timer of the space `id` fires, if it has one.
pub fn due_at(state: &State, id: &SpaceId) -> Option<UnixTime> {
    timer(state, id).map(|timer| timer.due_at)
}

/// The spaces whose timer is due at `now`.
fn due_spaces(state: &State, now: UnixTime) -> Vec<SpaceId> {
    (state.all::<TimerKind>())
        .filter(|timer| timer.due_at <= now)
        .map(|timer| timer.space_id.clone())
        .collect()
}

/// When the next timer fires.
fn next_due(state: &State) -> Option<UnixTime> {
    state.all::<TimerKind>().map(|timer| timer.due_at).min()
}

/// Fire the timer of the space `id` when it is still due at `now`: queue
/// its message and delete it together, so a timer set meanwhile is kept.
fn fire(tx: &Write<'_>, records: &dyn Records, id: &SpaceId, now: UnixTime) -> Result<FollowUps> {
    let state = tx.state();
    let Some(timer) = timer(&state, id).filter(|timer| timer.due_at <= now) else {
        return Ok(FollowUps::default());
    };
    cancel(tx, id);
    let kind = shoal_daemon_base::alerts::AlertKind::WakeTimer;
    messages::queue_shoal_message(tx, records, id, kind, &delivery(timer.message.as_deref()))
}

/// Hold the timer of the space `id` that failed to fire at `now` back
/// until `later`. A timer set since, which is not yet due, is left alone.
fn postpone(tx: &Write<'_>, id: &SpaceId, now: UnixTime, later: UnixTime) {
    let state = tx.state();
    if let Some(timer) = timer(&state, id).filter(|timer| timer.due_at <= now) {
        let postponed = StoredTimer {
            due_at: later,
            ..timer.clone()
        };
        tx.put(&TimerWriter::new(), postponed);
    }
}

/// What the agent receives when its timer fires with `message`.
fn delivery(message: Option<&str>) -> String {
    match message {
        Some(message) => format!("The timer you set with `shoal sleep` fired: {message}"),
        None => "The timer you set with `shoal sleep` fired.".to_owned(),
    }
}

impl Agents {
    /// Whether the space `id` has a timer.
    pub fn wake_timer_set(&self, id: &SpaceId) -> bool {
        due_at(&self.store.state(), id).is_some()
    }

    /// Fire the timers due at `now`, each on its own; when the next one is
    /// due.
    pub async fn fire_wake_timers(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        now: UnixTime,
    ) -> Result<Option<UnixTime>> {
        for id in due_spaces(&self.store.state(), now) {
            self.fire_wake_timer(daemon, id, now).await?;
        }
        Ok(next_due(&self.store.state()))
    }

    /// Fire the timer of the space `id` due at `now`, or hold it back
    /// [`RETRY_DELAY`] when its message cannot be queued, such as to a full
    /// message queue, so it holds up no other timer.
    async fn fire_wake_timer(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        id: SpaceId,
        now: UnixTime,
    ) -> Result<()> {
        let space = id.clone();
        let records = self.records.clone();
        match self
            .store
            .write(move |tx| fire(tx, &*records, &space, now))
            .await
        {
            Ok(follow_ups) => self.follow_up(daemon, follow_ups).await,
            Err(error) => {
                log!("wake timer of space {id}: {error:#}");
                let later = now + RETRY_DELAY;
                (self.store)
                    .write(move |tx| {
                        postpone(tx, &id, now, later);
                        Ok(())
                    })
                    .await?;
            }
        }
        Ok(())
    }
}

/// Fire each timer when it is due, waking early when one is set.
pub async fn run(agents: Arc<Agents>, daemon: Arc<dyn crate::daemon::Daemon>) {
    loop {
        let next = {
            let _operation = agents.gates.operation().await;
            agents
                .slow_record
                .pass(
                    "wake timers",
                    agents.fire_wake_timers(&*daemon, UnixTime::now()),
                )
                .await
        };
        let wait = match next {
            Ok(Some(due)) => due
                .duration_since(UnixTime::now())
                .clamp(Duration::from_secs(1), MAX_WAIT),
            Ok(None) => MAX_WAIT,
            Err(error) => {
                log!("wake timers: {error:#}");
                MAX_WAIT
            }
        };
        tokio::select! {
            () = agents.signals.wake_timer_set() => {}
            () = tokio::time::sleep(wait) => {}
        }
    }
}

#[cfg(test)]
mod tests;
