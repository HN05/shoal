use std::{collections::BTreeMap, path::PathBuf};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{agent_session_ids::AgentSessionId, space_ids::SpaceId};
use shoal_store::{
    Key, State, Write,
    kinds::{OnRemove, Reference},
};

shoal_store::stored_record! {
    /// Where the reading of one session's files ended, which goes with
    /// its space.
    pub(crate) PositionKind(Position) kind usage_positions {
        const REFERENCES: &'static [Reference<Position>] = &[Reference::table(
            "space",
            ("spaces", "id"),
            space_key,
            OnRemove::Cascade,
        )];

        fn key(position: &Position) -> Key {
            key(&position.space, &position.session)
        }

        fn space(position: &Position) -> Option<SpaceId> {
            Some(position.space.clone())
        }
    }
    schema = crate::migrations::SCHEMA;
    writer = PositionWriter;
    samples = vec![Position {
        space: SpaceId::from("space-0"),
        session: AgentSessionId::from("0b7f2c4e-1d3a-4c5b-9e8f-7a6b5c4d3e2f"),
        files: BTreeMap::from([
            (
                PathBuf::from("-work-app/0b7f2c4e.jsonl"),
                Recorded {
                    to: 48_211,
                    unfinished: true,
                    held: Vec::new(),
                },
            ),
            (
                PathBuf::from("-work-app/0b7f2c4e/subagents/agent-a42.jsonl"),
                Recorded {
                    to: 9_870,
                    unfinished: false,
                    held: vec![1_204],
                },
            ),
        ]),
    }];
}

/// What the readings of a session recorded of each of its files.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct Position {
    pub space: SpaceId,
    pub session: AgentSessionId,
    /// Each file, as its tool's session directory names it.
    pub files: BTreeMap<PathBuf, Recorded>,
}

/// What the readings of a session recorded of one of its files.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct Recorded {
    /// Where the whole records read end.
    pub to: u64,
    /// A response the file reported before `to` was not complete: still
    /// open, or waiting for its subagent's turn.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unfinished: bool,
    /// Where each report without an ID before `to` that was not recorded
    /// starts, since it waited for its subagent's turn.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub held: Vec<u64>,
}

impl Recorded {
    /// Whether a report without an ID, which starts at `offset`, was
    /// recorded.
    pub fn recorded_without_id(&self, offset: u64) -> bool {
        offset < self.to && !self.held.contains(&offset)
    }

    /// What it records of the file once the reading finished, which
    /// completes every response.
    pub fn finished(self) -> Self {
        Self {
            to: self.to,
            unfinished: false,
            held: Vec::new(),
        }
    }
}

fn key(space: &SpaceId, session: &AgentSessionId) -> Key {
    Key::of(&[space.as_str(), session.as_str()])
}

fn space_key(position: &Position) -> Option<Key> {
    Some(Key::new(position.space.as_str()))
}

/// Where the reading of `session` of the space `space` ended; none before
/// its first.
pub(crate) fn of(state: &State, space: &SpaceId, session: &AgentSessionId) -> Option<Position> {
    state.get::<PositionKind>(&key(space, session)).cloned()
}

/// Record where the reading of a session ended.
pub(crate) fn record(tx: &Write<'_>, position: Position) {
    tx.put(&PositionWriter::new(), position);
}
