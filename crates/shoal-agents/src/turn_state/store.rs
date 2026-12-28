//! How the store keeps each space's last reported turn state: core's record
//! holds the state and the execution that reported it, which the journal
//! and the tree's walks read, and the agents' record the rest, keyed on
//! it. The space's turn count is a record of its own, which outlasts the
//! state.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
use shoal_store::agent_states::{self, AgentStateKind, AgentStateWriter, StoredAgentState};
use shoal_store::among::Among;
use shoal_store::kinds::{OnRemove, Reference};
use shoal_store::{Key, State, Write};

use crate::kind_references::{self, OfSpace};
use crate::state::AgentState;
use crate::time::UnixTime;

shoal_store::stored_record! {
    /// What a space's last reported turn state keeps beside its state and
    /// execution, which goes with core's record of them.
    pub(crate) StateKind(StoredState) kind agent_states {
        const REFERENCES: &'static [Reference<StoredState>] = &[REPORTED];

        fn key(stored: &StoredState) -> Key {
            Key::new(stored.space_id.as_str())
        }

        fn space(stored: &StoredState) -> Option<SpaceId> {
            Some(stored.space_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = StateWriter;
    samples = vec![
        StoredState {
            space_id: "space-0".into(),
            since: UnixTime::from_seconds(1_795_721_037),
            prompt_cache_expires_at: Some(UnixTime::from_seconds(1_795_721_337)),
            interrupted: true,
            failed_wake: None,
        },
        StoredState {
            space_id: "space-1".into(),
            since: UnixTime::from_seconds(1_795_721_037),
            prompt_cache_expires_at: None,
            interrupted: false,
            failed_wake: None,
        },
        StoredState {
            space_id: "space-2".into(),
            since: UnixTime::from_seconds(1_795_721_037),
            prompt_cache_expires_at: None,
            interrupted: false,
            failed_wake: Some(FailedWake {
                error: "terminal unavailable".into(),
                told: false,
            }),
        },
        StoredState {
            space_id: "space-3".into(),
            since: UnixTime::from_seconds(1_795_721_037),
            prompt_cache_expires_at: None,
            interrupted: false,
            failed_wake: Some(FailedWake {
                error: "terminal unavailable".into(),
                told: true,
            }),
        },
    ];
}

shoal_store::stored_record! {
    /// How many turns a space's agents started.
    pub(crate) TurnKind(StoredTurn) kind space_turns {
        const REFERENCES: &'static [Reference<StoredTurn>] = &[kind_references::space()];

        fn key(stored: &StoredTurn) -> Key {
            Key::new(stored.space_id.as_str())
        }

        fn space(stored: &StoredTurn) -> Option<SpaceId> {
            Some(stored.space_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = TurnWriter;
    samples = ["space-0", "space-1"]
        .map(|space| StoredTurn {
            space_id: space.into(),
            turn: 3,
        })
        .into();
}

/// The agents' record of a state goes with core's.
const REPORTED: Reference<StoredState> = Reference::kind::<AgentStateKind>(
    "reported",
    |stored| Some(Key::new(stored.space_id.as_str())),
    OnRemove::Cascade,
);

/// What a state keeps beside core's record of it.
#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredState {
    space_id: SpaceId,
    since: UnixTime,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    prompt_cache_expires_at: Option<UnixTime>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    interrupted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    failed_wake: Option<FailedWake>,
}

/// A wake the agent's wrapper could not make while it idles.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct FailedWake {
    pub error: String,
    /// Whether an alert told of it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub told: bool,
}

/// A space's turn count.
#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredTurn {
    space_id: SpaceId,
    turn: i64,
}

impl OfSpace for StoredTurn {
    fn space_id(&self) -> &SpaceId {
        &self.space_id
    }
}

/// The state a space recorded last.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Recorded {
    pub state: AgentState,
    /// The execution that reported it, none for an agent Shoal did not
    /// launch.
    pub execution: Option<ExecutionId>,
    /// Since when the agent is in the state.
    pub since: UnixTime,
    pub prompt_cache_expires_at: Option<UnixTime>,
    /// Whether an interrupt ended the execution's last turn.
    pub interrupted: bool,
    /// The wake that failed since it went idle.
    pub failed_wake: Option<FailedWake>,
}

/// What `state` records of the state core's record `reported` holds.
fn recorded_of(state: &State, reported: &StoredAgentState) -> Option<(SpaceId, Recorded)> {
    let stored = state.get::<StateKind>(&Key::new(reported.space_id.as_str()))?;
    let recorded = Recorded {
        state: reported.state,
        execution: reported.execution_id.clone(),
        since: stored.since,
        prompt_cache_expires_at: stored.prompt_cache_expires_at,
        interrupted: stored.interrupted,
        failed_wake: stored.failed_wake.clone(),
    };
    Some((reported.space_id.clone(), recorded))
}

/// The state the space `id` recorded last.
pub(crate) fn recorded(state: &State, id: &SpaceId) -> Option<Recorded> {
    let reported = agent_states::get(state, id)?;
    recorded_of(state, reported).map(|(_, recorded)| recorded)
}

/// The state the agent `execution` runs reported last, with its space.
pub(crate) fn reported_by(state: &State, execution: &ExecutionId) -> Option<(SpaceId, Recorded)> {
    recorded_of(state, agent_states::of_execution(state, execution)?)
}

/// Every space's last recorded state.
pub(crate) fn all(state: &State) -> Vec<(SpaceId, Recorded)> {
    (agent_states::all(state))
        .filter_map(|reported| recorded_of(state, reported))
        .collect()
}

/// The last recorded states, of every space or only `id`, that an agent
/// can still be in: one reported from outside a tracked execution, or from
/// one a wrapper reports for.
pub(crate) fn current(state: &State, id: Option<&SpaceId>) -> Vec<(SpaceId, Recorded)> {
    let reported = all(state).into_iter();
    still_current(
        state,
        reported.filter(|(space, _)| id.is_none_or(|id| id == space)),
    )
}

/// The states [`current`] reads, of the spaces `among` covers.
pub(crate) fn current_among(state: &State, among: &Among) -> Vec<(SpaceId, Recorded)> {
    let reported = among
        .ids()
        .iter()
        .filter_map(|id| agent_states::get(state, id));
    still_current(state, reported.filter_map(|row| recorded_of(state, row)))
}

/// Those of `reported` an agent can still be in.
fn still_current(
    state: &State,
    reported: impl Iterator<Item = (SpaceId, Recorded)>,
) -> Vec<(SpaceId, Recorded)> {
    (reported)
        .filter(|(_, recorded)| {
            (recorded.execution.as_ref())
                .is_none_or(|execution| shoal_store::executions::connected(state, execution))
        })
        .collect()
}

/// Record `recorded` as the space `id`'s last state.
pub(crate) fn put(tx: &Write<'_>, id: &SpaceId, recorded: &Recorded) {
    let reported = StoredAgentState {
        space_id: id.clone(),
        state: recorded.state,
        execution_id: recorded.execution.clone(),
    };
    tx.put(&AgentStateWriter::new(), reported);
    let stored = StoredState {
        space_id: id.clone(),
        since: recorded.since,
        prompt_cache_expires_at: recorded.prompt_cache_expires_at,
        interrupted: recorded.interrupted,
        failed_wake: recorded.failed_wake.clone(),
    };
    tx.put(&StateWriter::new(), stored);
}

/// Keep `error`, with which a wake of the idle agent of the space `id`
/// failed. Whether an earlier one of this idle stretch was kept.
pub(crate) fn fail_wake(tx: &Write<'_>, id: &SpaceId, error: String) -> bool {
    let idle = recorded(&tx.state(), id).filter(|recorded| recorded.state == AgentState::Idle);
    let Some(mut recorded) = idle else {
        return false;
    };
    let told = (recorded.failed_wake.as_ref()).is_some_and(|failed| failed.told);
    let failed = Some(FailedWake { error, told });
    let earlier = std::mem::replace(&mut recorded.failed_wake, failed);
    // A sweep repeats one for as long as it lasts.
    if earlier != recorded.failed_wake {
        put(tx, id, &recorded);
    }
    earlier.is_some()
}

/// Mark the failed wake of the space `id` as told; whether it was untold.
pub(crate) fn tell_failed_wake(tx: &Write<'_>, id: &SpaceId) -> bool {
    let Some(mut recorded) = recorded(&tx.state(), id) else {
        return false;
    };
    let Some(failed) = (recorded.failed_wake.as_mut()).filter(|failed| !failed.told) else {
        return false;
    };
    failed.told = true;
    put(tx, id, &recorded);
    true
}

/// Forget the state the execution `id` reported, which ended.
pub(crate) fn forget_reported_by(tx: &Write<'_>, id: &ExecutionId) {
    if let Some(reported) = agent_states::of_execution(&tx.state(), id) {
        let key = Key::new(reported.space_id.as_str());
        tx.remove(&AgentStateWriter::new(), &key);
    }
}

/// The turns the agents of the space `id` started, which names the turn
/// its agent is in.
pub(crate) fn turn(state: &State, id: &SpaceId) -> i64 {
    let stored = state.get::<TurnKind>(&Key::new(id.as_str()));
    stored.map_or(0, |stored| stored.turn)
}

/// Count a turn the agent of the space `id` starts.
pub(crate) fn count_turn(tx: &Write<'_>, id: &SpaceId) {
    let turn = turn(&tx.state(), id) + 1;
    let space_id = id.clone();
    tx.put(&TurnWriter::new(), StoredTurn { space_id, turn });
}

/// Forget the state the space `id` reported, as when its agent is gone.
#[cfg(any(test, feature = "test-support"))]
pub fn forget(tx: &Write<'_>, id: &SpaceId) {
    tx.remove(&AgentStateWriter::new(), &Key::new(id.as_str()));
}

/// Move the start of the space `id`'s state back by `by`, as though it
/// began that much earlier.
#[cfg(any(test, feature = "test-support"))]
pub fn backdate(tx: &Write<'_>, id: &SpaceId, by: std::time::Duration) {
    if let Some(recorded) = recorded(&tx.state(), id) {
        let since = recorded.since - by;
        put(tx, id, &Recorded { since, ..recorded });
    }
}

/// Have the prompt cache of the space `id`'s agent expire at `at`.
#[cfg(any(test, feature = "test-support"))]
pub fn expire_cache_at(tx: &Write<'_>, id: &SpaceId, at: UnixTime) {
    if let Some(recorded) = recorded(&tx.state(), id) {
        let prompt_cache_expires_at = Some(at);
        let recorded = Recorded {
            prompt_cache_expires_at,
            ..recorded
        };
        put(tx, id, &recorded);
    }
}
