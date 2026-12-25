use crate::kind_references::{self, OfSpace};
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
use shoal_protocol::space_names::SpaceSelector;
use shoal_store::kinds::{Index, Reference};
use shoal_store::{Key, State, Write};
use std::{collections::HashMap, time::Duration};

use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use shoal_daemon_base::callers::{Caller, Requester};

use crate::{Agents, daemon::Daemon, log, state::AgentState, time::UnixTime};

pub const FLOOR: Duration = Duration::from_secs(10);

const MARGIN: u32 = 2;

const SPACE_REPLIES: usize = 10;

const USER_REPLIES: usize = 50;

const KEPT_REPLIES: usize = 500;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Engagement {
    pub interacted_at: Option<UnixTime>,
    pub turn_ended_at: Option<UnixTime>,
    pub previous_turn_ended_at: Option<UnixTime>,
}

impl Engagement {
    /// They interacted with it since its turn before the last ended.
    pub fn engaged(&self) -> bool {
        self.interacted_at.is_some_and(|interacted| {
            (self.previous_turn_ended_at).is_none_or(|ended| interacted > ended)
        })
    }

    fn turn_ended(self, at: UnixTime) -> Self {
        Self {
            previous_turn_ended_at: self.turn_ended_at,
            turn_ended_at: Some(at),
            ..self
        }
    }

    /// An earlier interaction recorded later does not undo a later one.
    fn interacted(self, at: UnixTime) -> Self {
        Self {
            interacted_at: Some(self.interacted_at.map_or(at, |last| last.max(at))),
            ..self
        }
    }

    fn reply(&self, at: UnixTime) -> Option<Duration> {
        let ended = self.turn_ended_at.filter(|ended| at >= *ended)?;
        let first = (self.interacted_at).is_none_or(|interacted| interacted < ended);
        (first && self.engaged()).then(|| at.duration_since(ended))
    }

    /// The wait lasts [`FLOOR`] for a user who is not engaged. For one who is,
    /// it lasts [`MARGIN`] times their `reply` time, between the floor and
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

    pub fn waits_for_user(
        &self,
        idle_since: UnixTime,
        reply: Option<Duration>,
        max_wait: Duration,
        now: UnixTime,
    ) -> bool {
        self.engaged() && now < self.wait_ends(idle_since, reply, max_wait)
    }
}

struct UserWait {
    sleeps: bool,
    max_wait: Duration,
    engagement: Engagement,
    reply: Option<Duration>,
}

shoal_store::stored_record! {
    pub(crate) EngagementKind(StoredEngagement) kind space_engagement {
        const REFERENCES: &'static [Reference<StoredEngagement>] = &[kind_references::space()];

        fn key(engagement: &StoredEngagement) -> Key {
            Key::new(engagement.space_id.as_str())
        }

        fn space(engagement: &StoredEngagement) -> Option<SpaceId> {
            Some(engagement.space_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = EngagementWriter;
    samples = vec![
        StoredEngagement {
            space_id: SpaceId::from("space-0"),
            interacted_at: Some(UnixTime::from_seconds(1_795_721_037)),
            turn_ended_at: Some(UnixTime::from_seconds(1_795_721_000)),
            previous_turn_ended_at: Some(UnixTime::from_seconds(1_795_720_000)),
        },
        StoredEngagement {
            space_id: SpaceId::from("space-1"),
            interacted_at: None,
            turn_ended_at: None,
            previous_turn_ended_at: None,
        },
    ];
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredEngagement {
    space_id: SpaceId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    interacted_at: Option<UnixTime>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    turn_ended_at: Option<UnixTime>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    previous_turn_ended_at: Option<UnixTime>,
}

impl OfSpace for StoredEngagement {
    fn space_id(&self) -> &SpaceId {
        &self.space_id
    }
}

impl StoredEngagement {
    fn of(space_id: &SpaceId, engagement: Engagement) -> Self {
        let Engagement {
            interacted_at,
            turn_ended_at,
            previous_turn_ended_at,
        } = engagement;
        Self {
            space_id: space_id.clone(),
            interacted_at,
            turn_ended_at,
            previous_turn_ended_at,
        }
    }

    fn engagement(&self) -> Engagement {
        Engagement {
            interacted_at: self.interacted_at,
            turn_ended_at: self.turn_ended_at,
            previous_turn_ended_at: self.previous_turn_ended_at,
        }
    }
}

shoal_store::stored_record! {
    /// Outlives its space, since it counts towards the user's own average.
    pub(crate) ReplyKind(StoredReply) kind reply_times {
        const INDEXES: &'static [Index<StoredReply>] = &[REPLIES_BY_SPACE];

        fn key(reply: &StoredReply) -> Key {
            reply_key(reply.number)
        }
    }
    schema = crate::SCHEMA;
    writer = ReplyWriter;
    samples = vec![StoredReply {
        number: 1,
        space_id: SpaceId::from("space-0"),
        seconds: 90,
    }];
}

const REPLIES_BY_SPACE: Index<StoredReply> = Index {
    name: "by_space",
    key: |reply| Some(Key::new(reply.space_id.as_str())),
};

#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredReply {
    number: u64,
    space_id: SpaceId,
    seconds: u64,
}

/// Padded so that keys sort as the numbers do.
fn reply_key(number: u64) -> Key {
    Key::new(format!("{number:020}"))
}

pub fn get(state: &State, id: &SpaceId) -> Engagement {
    (state.get::<EngagementKind>(&Key::new(id.as_str())))
        .map_or_else(Engagement::default, StoredEngagement::engagement)
}

fn put(tx: &Write<'_>, id: &SpaceId, engagement: Engagement) {
    tx.put(
        &EngagementWriter::new(),
        StoredEngagement::of(id, engagement),
    );
}

/// Only leaving working or waiting for idle ends a turn. A session that starts
/// idle ends none.
pub fn follow_state(
    tx: &Write<'_>,
    id: &SpaceId,
    previous: Option<AgentState>,
    state: AgentState,
    at: UnixTime,
) {
    let ends_turn = state == AgentState::Idle
        && matches!(previous, Some(AgentState::Working | AgentState::Waiting));
    if ends_turn {
        put(tx, id, get(&tx.state(), id).turn_ended(at));
    }
}

fn interact(tx: &Write<'_>, id: &SpaceId, at: UnixTime) {
    let engagement = get(&tx.state(), id);
    if let Some(reply) = engagement.reply(at) {
        record_reply(tx, id, reply);
    }
    put(tx, id, engagement.interacted(at));
}

fn record_reply(tx: &Write<'_>, id: &SpaceId, reply: Duration) {
    let state = tx.state();
    let numbers: Vec<u64> = state.all::<ReplyKind>().map(|kept| kept.number).collect();
    let number = numbers.last().map_or(1, |last| last + 1);
    let writer = ReplyWriter::new();
    let reply = StoredReply {
        number,
        space_id: id.clone(),
        seconds: reply.as_secs(),
    };
    tx.put(&writer, reply);
    let surplus = (numbers.len() + 1).saturating_sub(KEPT_REPLIES);
    for old in &numbers[..surplus] {
        tx.remove(&writer, &reply_key(*old));
    }
}

/// Falls back to the user's average over every space.
fn reply_time(state: &State, id: &SpaceId, cap: Duration) -> Option<Duration> {
    let own: Vec<&StoredReply> =
        (state.find::<ReplyKind>(&REPLIES_BY_SPACE, &Key::new(id.as_str()))).collect();
    let every: Vec<&StoredReply>;
    let replies = if own.is_empty() {
        every = state.all::<ReplyKind>().collect();
        latest(&every, USER_REPLIES)
    } else {
        latest(&own, SPACE_REPLIES)
    };
    average_reply(&replies, cap)
}

fn latest(replies: &[&StoredReply], count: usize) -> Vec<Duration> {
    let from = replies.len().saturating_sub(count);
    (replies[from..].iter())
        .map(|reply| Duration::from_secs(reply.seconds))
        .collect()
}

fn average_reply(replies: &[Duration], cap: Duration) -> Option<Duration> {
    let count = u32::try_from(replies.len())
        .ok()
        .filter(|count| *count > 0)?;
    let total: Duration = replies.iter().map(|reply| (*reply).min(cap)).sum();
    Some(total / count)
}

fn interactions(state: &State) -> HashMap<SpaceId, UnixTime> {
    (state.all::<EngagementKind>())
        .filter_map(|engagement| Some((engagement.space_id.clone(), engagement.interacted_at?)))
        .collect()
}

impl Agents {
    pub async fn record_interaction(&self, id: &SpaceId, at: UnixTime) -> Result<()> {
        let id = id.to_owned();
        self.store
            .write(move |tx| {
                interact(tx, &id, at);
                Ok(())
            })
            .await
    }

    pub async fn sleeps_at(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        idle_since: UnixTime,
    ) -> Result<Option<UnixTime>> {
        let wait = self.user_wait(daemon, id).await?;
        let ends = || (wait.engagement).wait_ends(idle_since, wait.reply, wait.max_wait);
        Ok(wait.sleeps.then(ends))
    }

    /// The space's `[sleep]` settings bound the wait, whether or not they put
    /// idle agents to sleep.
    pub async fn waits_for_engaged_user(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        idle_since: UnixTime,
        now: UnixTime,
    ) -> Result<bool> {
        let wait = self.user_wait(daemon, id).await?;
        Ok((wait.engagement).waits_for_user(idle_since, wait.reply, wait.max_wait, now))
    }

    async fn user_wait(&self, daemon: &dyn Daemon, id: &SpaceId) -> Result<UserWait> {
        let space = daemon.spaces().space_by_id(id).await?;
        let sleep = daemon
            .settings()
            .space_settings(&space)
            .await?
            .sleep
            .clone();
        let max_wait = Duration::from_secs(sleep.max_wait_minutes.saturating_mul(60));
        let state = self.store.state();
        Ok(UserWait {
            sleeps: sleep.enabled,
            max_wait,
            engagement: get(&state, id),
            reply: reply_time(&state, id, max_wait),
        })
    }

    pub fn engaged(&self, id: &SpaceId) -> bool {
        get(&self.store.state(), id).engaged()
    }

    pub fn interactions(&self) -> HashMap<SpaceId, UnixTime> {
        interactions(&self.store.state())
    }

    /// A scoped caller, such as a coordinator, is not the user.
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

    /// A failure only logs, since the request it comes with goes on.
    pub async fn note_interaction(&self, daemon: &dyn Daemon, selector: &SpaceSelector) {
        let recorded = async {
            let id = daemon.spaces().select_space_id(selector).await?;
            self.record_interaction(&id, UnixTime::now()).await
        };
        if let Err(error) = recorded.await {
            log!("interaction with {selector} not recorded: {error:#}");
        }
    }

    pub async fn record_agent_interaction(&self, execution: &ExecutionId) {
        let id = execution.to_owned();
        let recorded = self.store.write(move |tx| {
            let Some(execution) = shoal_store::find_execution(&tx.state(), &id)? else {
                return Ok(());
            };
            interact(tx, &execution.space_id, UnixTime::now());
            Ok(())
        });
        if let Err(error) = recorded.await {
            log!("interaction with execution {execution} not recorded: {error:#}");
        }
    }
}

#[cfg(test)]
mod tests;
