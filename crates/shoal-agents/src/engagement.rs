//! The user's interactions with each space's agent: whether they are engaged
//! with it, and how long they take to come back to it after a turn, which sets
//! how long it waits for them before it sleeps.
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
use shoal_protocol::space_names::SpaceSelector;
use shoal_store::Write;
use std::{collections::HashMap, time::Duration};

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_store::records::Json;

use shoal_daemon_base::callers::{Caller, Requester};

use crate::{Agents, daemon::Daemon, log, state::AgentState, time::UnixTime};

/// How long an idle agent waits before it sleeps, at the least, which
/// lets its hooks settle and a follow-up turn start.
pub const FLOOR: Duration = Duration::from_secs(10);

/// How many times the user's reply time an agent they are engaged with
/// waits for them.
const MARGIN: u32 = 2;

/// How many of a space's latest reply times make its own average.
const SPACE_REPLIES: i64 = 10;

/// How many of the latest reply times over every space make the user's
/// average, which a space without its own takes.
const USER_REPLIES: i64 = 50;

/// How many reply times the store keeps, the latest.
const KEPT_REPLIES: i64 = 500;

/// What the store knows of the user's interactions with a space's agent.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Engagement {
    /// When the user last interacted with it.
    pub interacted_at: Option<UnixTime>,
    /// When its last turn ended.
    pub turn_ended_at: Option<UnixTime>,
    /// When the turn before that ended.
    pub previous_turn_ended_at: Option<UnixTime>,
}

impl Engagement {
    /// Whether the user is engaged with the agent: they interacted with it
    /// since its turn before the last ended.
    pub fn engaged(&self) -> bool {
        self.interacted_at.is_some_and(|interacted| {
            (self.previous_turn_ended_at).is_none_or(|ended| interacted > ended)
        })
    }

    /// It once a turn ended at `at`.
    fn turn_ended(self, at: UnixTime) -> Self {
        Self {
            previous_turn_ended_at: self.turn_ended_at,
            turn_ended_at: Some(at),
            ..self
        }
    }

    /// It once the user interacted at `at`, which an earlier interaction
    /// recorded later does not undo.
    fn interacted(self, at: UnixTime) -> Self {
        Self {
            interacted_at: Some(self.interacted_at.map_or(at, |last| last.max(at))),
            ..self
        }
    }

    /// The reply time an interaction at `at` gives: how long after the last
    /// turn's end it came, when it is the first since that turn ended and
    /// the user was engaged with the turn.
    fn reply(&self, at: UnixTime) -> Option<Duration> {
        let ended = self.turn_ended_at.filter(|ended| at >= *ended)?;
        let first = (self.interacted_at).is_none_or(|interacted| interacted < ended);
        (first && self.engaged()).then(|| at.duration_since(ended))
    }

    /// When an agent idle since `idle_since` stops waiting for the user:
    /// after [`FLOOR`] for one they are not engaged with; for one they are,
    /// after [`MARGIN`] times their `reply` time, between the floor and
    /// `max_wait`, or `max_wait` without one, counted from their last
    /// interaction where that came later.
    pub fn wait_ends(
        &self,
        idle_since: UnixTime,
        reply: Option<Duration>,
        max_wait: Duration,
    ) -> UnixTime {
        if !self.engaged() {
            return idle_since + FLOOR;
        }
        let from = (self.interacted_at).map_or(idle_since, |at| at.max(idle_since));
        let max_wait = max_wait.max(FLOOR);
        from + reply.map_or(max_wait, |reply| (reply * MARGIN).clamp(FLOOR, max_wait))
    }
}

shoal_store::stored_record! {
    /// When the user last interacted with a space's agent and when its last
    /// turns ended.
    pub EngagementRecord(StoredEngagement) in space_engagement.record;
    schema = crate::SCHEMA;
    samples = vec![
        StoredEngagement {
            interacted_at: Some(UnixTime::from_seconds(1_795_721_037)),
            turn_ended_at: Some(UnixTime::from_seconds(1_795_721_000)),
            previous_turn_ended_at: Some(UnixTime::from_seconds(1_795_720_000)),
        },
        StoredEngagement {
            interacted_at: None,
            turn_ended_at: None,
            previous_turn_ended_at: None,
        },
    ];
}

/// What a space's engagement row keeps of its [`Engagement`].
#[derive(Serialize, Deserialize, JsonSchema)]
pub struct StoredEngagement {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    interacted_at: Option<UnixTime>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    turn_ended_at: Option<UnixTime>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    previous_turn_ended_at: Option<UnixTime>,
}

impl StoredEngagement {
    fn of(engagement: Engagement) -> Json<EngagementRecord> {
        let Engagement {
            interacted_at,
            turn_ended_at,
            previous_turn_ended_at,
        } = engagement;
        Json::new(Self {
            interacted_at,
            turn_ended_at,
            previous_turn_ended_at,
        })
    }

    fn engagement(self) -> Engagement {
        let Self {
            interacted_at,
            turn_ended_at,
            previous_turn_ended_at,
        } = self;
        Engagement {
            interacted_at,
            turn_ended_at,
            previous_turn_ended_at,
        }
    }
}

shoal_store::stored_record! {
    /// How long the user took to come back to an agent after its turn.
    pub ReplyRecord(StoredReply) in reply_times.record;
    schema = crate::SCHEMA;
    samples = vec![StoredReply { seconds: 90 }];
}

/// What a reply time's row keeps.
#[derive(Serialize, Deserialize, JsonSchema)]
pub struct StoredReply {
    seconds: u64,
}

/// The engagement recorded for the space `id`.
pub fn get(db: &Connection, id: &SpaceId) -> Result<Engagement> {
    let record = db
        .query_row(
            "SELECT record FROM space_engagement WHERE space_id=?1",
            [id],
            |row| row.get::<_, Json<EngagementRecord>>(0),
        )
        .optional()?;
    Ok(record.map_or_else(Engagement::default, |record| {
        record.into_inner().engagement()
    }))
}

/// Record `engagement` for the space `id`.
fn put(db: &Write<'_>, id: &SpaceId, engagement: Engagement) -> Result<()> {
    db.execute(
        "INSERT INTO space_engagement(space_id,record) VALUES (?1,?2)
         ON CONFLICT(space_id) DO UPDATE SET record=excluded.record",
        params![id, StoredEngagement::of(engagement)],
    )?;
    Ok(())
}

/// Record the turn that a report of `state` after `previous` ends at `at`
/// for the agent of the space `id`: one that leaves working or waiting for
/// idle. A session that starts idle ends none.
pub fn follow_state(
    db: &Write<'_>,
    id: &SpaceId,
    previous: Option<AgentState>,
    state: AgentState,
    at: UnixTime,
) -> Result<()> {
    let ends_turn = state == AgentState::Idle
        && matches!(previous, Some(AgentState::Working | AgentState::Waiting));
    if ends_turn {
        put(db, id, get(db, id)?.turn_ended(at))?;
    }
    Ok(())
}

/// Record that the user interacted with the agent of the space `id` at
/// `at`, with the reply time it gives.
fn interact(db: &Write<'_>, id: &SpaceId, at: UnixTime) -> Result<()> {
    let engagement = get(db, id)?;
    if let Some(reply) = engagement.reply(at) {
        let reply = StoredReply {
            seconds: reply.as_secs(),
        };
        db.execute(
            "INSERT INTO reply_times(space_id,record) VALUES (?1,?2)",
            params![id, Json::<ReplyRecord>::new(reply)],
        )?;
        db.execute(
            "DELETE FROM reply_times WHERE id <=
                 (SELECT id FROM reply_times ORDER BY id DESC LIMIT 1 OFFSET ?1)",
            [KEPT_REPLIES],
        )?;
    }
    put(db, id, engagement.interacted(at))
}

/// How long the user takes to come back to the agent of the space `id`
/// after a turn: the average of the space's latest reply times, else of
/// the user's over every space, each counted at most `cap`; none without
/// any.
fn reply_time(db: &Connection, id: &SpaceId, cap: Duration) -> Result<Option<Duration>> {
    let average = |space: Option<&SpaceId>, count: i64| -> Result<Option<Duration>> {
        let mut statement = db.prepare_cached(
            "SELECT record FROM reply_times WHERE ?1 IS NULL OR space_id=?1
             ORDER BY id DESC LIMIT ?2",
        )?;
        let replies = statement.query_map(params![space, count], |row| {
            let record: Json<ReplyRecord> = row.get(0)?;
            Ok(Duration::from_secs(record.into_inner().seconds))
        })?;
        Ok(average_reply(
            &replies.collect::<rusqlite::Result<Vec<_>>>()?,
            cap,
        ))
    };
    match average(Some(id), SPACE_REPLIES)? {
        Some(average) => Ok(Some(average)),
        None => average(None, USER_REPLIES),
    }
}

/// The average of `replies`, each counted at most `cap`; none without any.
fn average_reply(replies: &[Duration], cap: Duration) -> Option<Duration> {
    let count = u32::try_from(replies.len())
        .ok()
        .filter(|count| *count > 0)?;
    let total: Duration = replies.iter().map(|reply| (*reply).min(cap)).sum();
    Some(total / count)
}

/// When the user last interacted with the agent of each space.
fn interactions(db: &Connection) -> Result<HashMap<SpaceId, UnixTime>> {
    let mut statement = db.prepare("SELECT space_id,record FROM space_engagement")?;
    let rows = statement.query_map([], |row| {
        let record: Json<EngagementRecord> = row.get(1)?;
        Ok((row.get(0)?, record.into_inner().interacted_at))
    })?;
    let rows = rows.collect::<rusqlite::Result<Vec<(SpaceId, Option<UnixTime>)>>>()?;
    Ok((rows.into_iter())
        .filter_map(|(space, at)| Some((space, at?)))
        .collect())
}

impl Agents {
    /// Record that the user interacted with the agent of the space `id` at
    /// `at`.
    pub async fn record_interaction(&self, id: &SpaceId, at: UnixTime) -> Result<()> {
        let id = id.to_owned();
        self.store.write(move |tx| interact(tx, &id, at)).await
    }

    /// When the idle agent of the space `id`, idle since `idle_since`, goes
    /// to sleep under the space's `[sleep]` settings; none where they keep
    /// idle agents running.
    pub async fn sleeps_at(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        idle_since: UnixTime,
    ) -> Result<Option<UnixTime>> {
        let space = daemon.spaces().space_by_id(id).await?;
        let sleep = daemon
            .settings()
            .space_settings(&space)
            .await?
            .sleep
            .clone();
        if !sleep.enabled {
            return Ok(None);
        }
        let max_wait = Duration::from_secs(sleep.max_wait_minutes.saturating_mul(60));
        let id = id.to_owned();
        let (engagement, reply) = (self.store)
            .read(move |db| Ok((get(db, &id)?, reply_time(db, &id, max_wait)?)))
            .await?;
        Ok(Some(engagement.wait_ends(idle_since, reply, max_wait)))
    }

    /// Whether the user is engaged with the agent of the space `id`.
    pub async fn engaged(&self, id: &SpaceId) -> Result<bool> {
        let id = id.to_owned();
        Ok(self.store.read(move |db| get(db, &id)).await?.engaged())
    }

    /// When the user last interacted with the agent of each space.
    pub async fn interactions(&self) -> Result<HashMap<SpaceId, UnixTime>> {
        self.store.read(|db| interactions(db)).await
    }

    /// Record that the user interacted with the agent of the space
    /// `selector` names, when `caller` is the user: a scoped caller, such
    /// as a coordinator, is not.
    pub async fn record_user_interaction(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        selector: &SpaceSelector,
    ) {
        if caller.interacts_as_user() {
            self.note_interaction(daemon, selector).await;
        }
    }

    /// Record that the user interacted with the agent of each space their
    /// message `reached`, when `caller` is the user.
    pub async fn record_users_message(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        reached: &shoal_protocol::alerts::Reached,
    ) {
        let spaces = [&reached.now, &reached.on_start].into_iter();
        let recipients: Vec<SpaceSelector> = spaces
            .flatten()
            .map(|reached| SpaceSelector::id(&reached.space.id))
            .collect();
        for recipient in &recipients {
            self.record_user_interaction(daemon, caller, recipient)
                .await;
        }
    }

    /// Record that the user interacted with the agent of the space
    /// `selector` names now. A failure only logs, since the request it comes
    /// with goes on.
    pub async fn note_interaction(&self, daemon: &dyn Daemon, selector: &SpaceSelector) {
        let recorded = async {
            let id = daemon.spaces().space(selector).await?.id;
            self.record_interaction(&id, UnixTime::now()).await
        };
        if let Err(error) = recorded.await {
            log!("interaction with {selector} not recorded: {error:#}");
        }
    }

    /// Record that the user interacted with the agent `execution` runs, as
    /// by a key on its sleep screen, logging a failure.
    pub async fn record_agent_interaction(&self, execution: &ExecutionId) {
        let id = execution.to_owned();
        let recorded = self.store.write(move |tx| {
            let Some(execution) = shoal_store::find_execution(tx, &id)? else {
                return Ok(());
            };
            interact(tx, &execution.space_id, UnixTime::now())
        });
        if let Err(error) = recorded.await {
            log!("interaction with execution {execution} not recorded: {error:#}");
        }
    }
}

#[cfg(test)]
mod tests;
