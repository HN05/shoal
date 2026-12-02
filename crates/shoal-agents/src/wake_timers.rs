//! The timer `shoal sleep --for` or `--until` sets for a space, which sends the
//! space's agent its message when due. `docs/design/agent-lifecycle.md` says
//! how long it lasts.
use shoal_store::Write;
use std::{sync::Arc, time::Duration};

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_daemon_base::slow_record;
use shoal_store::records::Json;

use crate::time::UnixTime;
use crate::{Agents, daemon::Records, log, messages};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::sleep::WakeTimer;

/// The longest the loop waits before reading the clock again, so a timer
/// fires on time after the machine slept, which pauses the waits' clock.
const MAX_WAIT: Duration = Duration::from_secs(60);

/// How long a timer whose message could not be queued waits to fire again.
const RETRY_DELAY: Duration = Duration::from_secs(60);

shoal_store::stored_record! {
    /// When a space's timer fires, and the message it sends then.
    pub TimerRecord(StoredTimer) in space_wake_timers.record;
    schema = crate::SCHEMA;
    samples = vec![
        StoredTimer {
            due_at: UnixTime::from_seconds(1_795_721_037),
            message: Some("Check whether CI finished".into()),
        },
        StoredTimer {
            due_at: UnixTime::from_seconds(1_795_721_037),
            message: None,
        },
    ];
}

/// What a timer's row keeps.
#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub struct StoredTimer {
    due_at: UnixTime,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    message: Option<String>,
}

/// Give the space `id` `timer`, replacing the one it had.
pub fn set(db: &Write<'_>, id: &SpaceId, timer: &WakeTimer) -> Result<()> {
    let timer = StoredTimer {
        due_at: timer.at,
        message: timer.message.clone(),
    };
    put(db, id, timer)
}

fn put(db: &Write<'_>, id: &SpaceId, timer: StoredTimer) -> Result<()> {
    db.execute(
        "INSERT INTO space_wake_timers(space_id,record) VALUES (?1,?2)
         ON CONFLICT(space_id) DO UPDATE SET record=excluded.record",
        params![id, Json::<TimerRecord>::new(timer)],
    )?;
    Ok(())
}

/// Cancel the timer of the space `id`, if it has one.
pub fn cancel(db: &Write<'_>, id: &SpaceId) -> Result<()> {
    db.execute("DELETE FROM space_wake_timers WHERE space_id=?1", [id])?;
    Ok(())
}

/// The timer of the space `id`, if it has one.
fn timer(db: &Connection, id: &SpaceId) -> Result<Option<StoredTimer>> {
    let record = db
        .prepare_cached("SELECT record FROM space_wake_timers WHERE space_id=?1")?
        .query_row([id], |row| row.get::<_, Json<TimerRecord>>(0))
        .optional()?;
    Ok(record.map(Json::into_inner))
}

/// Every space's timer.
fn timers(db: &Connection) -> Result<Vec<(SpaceId, StoredTimer)>> {
    let mut statement = db.prepare("SELECT space_id,record FROM space_wake_timers")?;
    let rows = statement.query_map([], |row| {
        let record: Json<TimerRecord> = row.get(1)?;
        Ok((row.get(0)?, record.into_inner()))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// When the timer of the space `id` fires, if it has one.
pub fn due_at(db: &Connection, id: &SpaceId) -> Result<Option<UnixTime>> {
    Ok(timer(db, id)?.map(|timer| timer.due_at))
}

/// The spaces whose timer is due at `now`.
fn due_spaces(db: &Connection, now: UnixTime) -> Result<Vec<SpaceId>> {
    Ok((timers(db)?.into_iter())
        .filter(|(_, timer)| timer.due_at <= now)
        .map(|(space, _)| space)
        .collect())
}

/// When the next timer fires.
fn next_due(db: &Connection) -> Result<Option<UnixTime>> {
    Ok(timers(db)?.into_iter().map(|(_, timer)| timer.due_at).min())
}

/// Fire the timer of the space `id` when it is still due at `now`: queue
/// its message and delete it together, so a timer set meanwhile is kept.
/// Whether a message was queued.
fn fire(tx: &Write<'_>, records: &dyn Records, id: &SpaceId, now: UnixTime) -> Result<bool> {
    let Some(timer) = timer(tx, id)?.filter(|timer| timer.due_at <= now) else {
        return Ok(false);
    };
    cancel(tx, id)?;
    let kind = shoal_daemon_base::alerts::AlertKind::WakeTimer;
    let queued =
        messages::queue_shoal_message(tx, records, id, kind, &delivery(timer.message.as_deref()))?;
    Ok(queued.is_some())
}

/// Hold the timer of the space `id` that failed to fire at `now` back
/// until `later`. A timer set since, which is not yet due, is left alone.
fn postpone(db: &Write<'_>, id: &SpaceId, now: UnixTime, later: UnixTime) -> Result<()> {
    if let Some(timer) = timer(db, id)?.filter(|timer| timer.due_at <= now) {
        put(
            db,
            id,
            StoredTimer {
                due_at: later,
                ..timer
            },
        )?;
    }
    Ok(())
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
    pub async fn wake_timer_set(&self, id: &SpaceId) -> Result<bool> {
        let id = id.to_owned();
        let due_at = self.store.read(move |tx| due_at(tx, &id)).await?;
        Ok(due_at.is_some())
    }

    /// Fire the timers due at `now`, each on its own; when the next one is
    /// due.
    pub async fn fire_wake_timers(&self, now: UnixTime) -> Result<Option<UnixTime>> {
        let mut queued = false;
        for id in self.store.read(move |db| due_spaces(db, now)).await? {
            queued |= self.fire_wake_timer(id, now).await?;
        }
        if queued {
            self.signals.message_queued();
        }
        self.store.read(next_due).await
    }

    /// Fire the timer of the space `id` due at `now`, or hold it back
    /// [`RETRY_DELAY`] when its message cannot be queued, such as to a full
    /// message queue, so it holds up no other timer. Whether a message was
    /// queued.
    async fn fire_wake_timer(&self, id: SpaceId, now: UnixTime) -> Result<bool> {
        let space = id.clone();
        let records = self.records.clone();
        match self
            .store
            .write(move |tx| fire(tx, &*records, &space, now))
            .await
        {
            Ok(queued) => Ok(queued),
            Err(error) => {
                log!("wake timer of space {id}: {error:#}");
                let later = now + RETRY_DELAY;
                (self.store)
                    .write(move |tx| postpone(tx, &id, now, later))
                    .await?;
                Ok(false)
            }
        }
    }
}

/// Fire each timer when it is due, waking early when one is set.
pub async fn run(agents: Arc<Agents>) {
    loop {
        let next = {
            let _operation = agents.gates.operation().await;
            slow_record::pass("wake timers", agents.fire_wake_timers(UnixTime::now())).await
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
