//! The handoffs of a space's work from one agent tool to another. The new
//! agent's first session report completes a handoff, which journals it.
use crate::Write;
use std::collections::HashMap;

use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{
    agent_session_ids::AgentSessionId, execution_ids::ExecutionId, space_ids::SpaceId,
};
use shoal_protocol::events::{HandoffEvent, SpaceEvent};
use shoal_protocol::transcripts::HandedOverSession;

use crate::kinds::Index;
use crate::{Key, State};

crate::stored_record! {
    /// A handoff, by its space and its number there.
    pub(crate) HandoffKind(StoredHandoff) kind agent_handoffs {
        const INDEXES: &'static [Index<StoredHandoff>] = &[BY_SPACE];

        fn key(handoff: &StoredHandoff) -> Key {
            handoff_key(&handoff.space_id, handoff.number)
        }

        fn space(handoff: &StoredHandoff) -> Option<SpaceId> {
            Some(handoff.space_id.clone())
        }

        fn change_event(old: Option<&StoredHandoff>, new: &StoredHandoff) -> Option<(SpaceId, SpaceEvent)> {
            let waited = old.is_none_or(|old| old.session.is_none());
            let session = new.session.clone().filter(|_| waited)?;
            let mut to = new.to.clone();
            to.session = Some(session);
            let handoff = HandoffEvent {
                from: new.from.clone(),
                to,
            };
            let event = SpaceEvent::Converted {
                handoff: Some(Box::new(handoff)),
            };
            Some((new.space_id.clone(), event))
        }
    }
    schema = crate::CORE;
    writer = HandoffWriter;
    samples = tests::samples();
}

/// The handoffs of each space.
const BY_SPACE: Index<StoredHandoff> = Index {
    name: "by_space",
    key: |handoff| Some(Key::new(handoff.space_id.as_str())),
};

/// A handoff: its space and its number there, its two sides, and the
/// session of the new agent that completed it.
#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredHandoff {
    space_id: SpaceId,
    number: u64,
    from: HandedOverSession,
    to: HandedOverSession,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    session: Option<AgentSessionId>,
}

fn handoff_key(space: &SpaceId, number: u64) -> Key {
    Key::of(&[space.as_str(), &number.to_string()])
}

/// The handoffs of the space `id`, in the order they were recorded.
fn of_space<'s>(state: &'s State, id: &SpaceId) -> Vec<&'s StoredHandoff> {
    let mut handoffs: Vec<_> = state
        .find::<HandoffKind>(&BY_SPACE, &Key::new(id.as_str()))
        .collect();
    handoffs.sort_by_key(|handoff| handoff.number);
    handoffs
}

/// Delete the handoffs of the space `id`, once this machine keeps no
/// record of the space.
pub fn forget(tx: &Write<'_>, id: &SpaceId) {
    for handoff in of_space(&tx.state(), id) {
        tx.remove(
            &HandoffWriter::new(),
            &handoff_key(&handoff.space_id, handoff.number),
        );
    }
}

/// Record that the agent `to` names takes the work of the space `space_id`
/// over from the session `from`. An earlier handoff of the space whose
/// agent never reported a session goes: nothing continues from it.
pub fn record(
    tx: &Write<'_>,
    space_id: &SpaceId,
    from: &HandedOverSession,
    to: &HandedOverSession,
) {
    let state = tx.state();
    let handoffs = of_space(&state, space_id);
    let number = handoffs.last().map_or(1, |last| last.number + 1);
    for waiting in handoffs.iter().filter(|handoff| handoff.session.is_none()) {
        tx.remove(
            &HandoffWriter::new(),
            &handoff_key(&waiting.space_id, waiting.number),
        );
    }
    let handoff = StoredHandoff {
        space_id: space_id.clone(),
        number,
        from: from.clone(),
        to: to.clone(),
        session: None,
    };
    tx.put(&HandoffWriter::new(), handoff);
}

/// Complete the handoff of the space `space_id` that waits for a session of
/// the agent `execution` runs, which reported `session`.
pub fn started(
    tx: &Write<'_>,
    space_id: &SpaceId,
    execution: &ExecutionId,
    session: &AgentSessionId,
) -> Result<()> {
    let state = tx.state();
    let recorded = crate::executions::get(&state, execution);
    let Some(agent) = recorded.and_then(|run| run.details.agent.clone()) else {
        return Ok(());
    };
    let waiting = (of_space(&state, space_id).into_iter())
        .filter(|handoff| handoff.session.is_none() && handoff.to.agent == agent);
    for handoff in waiting {
        let completed = StoredHandoff {
            session: Some(session.clone()),
            ..handoff.clone()
        };
        tx.put(&HandoffWriter::new(), completed);
    }
    Ok(())
}

/// The session each session a handoff of the space `space_id` started
/// took over from, by the session it started.
pub fn continued_from(
    state: &State,
    space_id: &SpaceId,
) -> HashMap<AgentSessionId, HandedOverSession> {
    (of_space(state, space_id).into_iter())
        .filter_map(|handoff| Some((handoff.session.clone()?, handoff.from.clone())))
        .collect()
}

#[cfg(test)]
mod tests;
