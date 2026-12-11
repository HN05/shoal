use std::{collections::BTreeMap, path::PathBuf};

use anyhow::{Result, ensure};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{
    agent_session_ids::AgentSessionId, execution_ids::ExecutionId, space_ids::SpaceId,
};
use shoal_protocol::agent::Agent;
use shoal_store::{
    Key, State, Write,
    kinds::{OnRemove, Reference},
};

shoal_store::stored_record! {
    /// What usage read of one session of a space's agents, and whether its
    /// agent ended, which goes with its space.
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
    samples = vec![
        Position {
            space: SpaceId::from("space-0"),
            session: AgentSessionId::from("0b7f2c4e-1d3a-4c5b-9e8f-7a6b5c4d3e2f"),
            agent: Agent::from("claude"),
            execution: ExecutionId::from("6d9b3c1e-8f2a-4b7e-9c1d-2a3b4c5d6e7f"),
            stage: Stage::Reading,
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
        },
        Position {
            space: SpaceId::from("space-0"),
            session: AgentSessionId::from("019a2b3c-4d5e-7f60-8a9b-0c1d2e3f4a5b"),
            agent: Agent::from("codex"),
            execution: ExecutionId::from("9a8b7c6d-5e4f-4a3b-8c2d-1e0f9a8b7c6d"),
            stage: Stage::Ended,
            files: BTreeMap::new(),
        },
        Position {
            space: SpaceId::from("space-1"),
            session: AgentSessionId::from("0b7f2c4e-1d3a-4c5b-9e8f-7a6b5c4d3e2f"),
            agent: Agent::from("claude"),
            execution: ExecutionId::from("6d9b3c1e-8f2a-4b7e-9c1d-2a3b4c5d6e7f"),
            stage: Stage::Finished,
            files: BTreeMap::new(),
        },
    ];
}

/// What usage read of a session's files, and whether its agent ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct Position {
    pub space: SpaceId,
    pub session: AgentSessionId,
    /// The agent that runs the session, as the execution `execution`.
    pub agent: Agent,
    pub execution: ExecutionId,
    pub stage: Stage,
    /// Each file, as its tool's session directory names it.
    pub files: BTreeMap<PathBuf, Recorded>,
}

/// Where a session's reading stands with its agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Stage {
    /// Its agent may still run.
    Reading,
    /// Its agent ended, and a reading still has to finish the session.
    Ended,
    /// A reading finished the session after its agent ended.
    Finished,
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

impl Position {
    /// The position a reading leaves, which `read` says, over `previous`,
    /// what the store holds now. Another execution that took the session
    /// over since the reading began keeps it, with the files the reading
    /// recorded. An end recorded meanwhile stays for the next reading to
    /// finish, unless this one finished the session.
    pub fn after_reading(previous: Option<&Self>, read: Self) -> Self {
        match previous {
            Some(previous) if previous.execution != read.execution => Self {
                agent: previous.agent.clone(),
                execution: previous.execution.clone(),
                stage: previous.stage,
                ..read
            },
            Some(previous) if previous.stage == Stage::Ended && read.stage == Stage::Reading => {
                Self {
                    stage: Stage::Ended,
                    ..read
                }
            }
            _ => read,
        }
    }

    /// Whether `read`, a reading that finished the session, comes too late:
    /// `previous`, what the store holds now, names another execution, which
    /// resumed the session meanwhile, whatever became of it since, and
    /// whose responses it may have completed too early.
    pub fn superseded(previous: Option<&Self>, read: &Self) -> bool {
        previous.is_some_and(|previous| {
            read.stage == Stage::Finished && previous.execution != read.execution
        })
    }

    /// The position once the agent `execution` reported that it runs
    /// `session` as `agent`, over `previous`, what the store holds of the
    /// session; none where that changes nothing.
    pub fn after_report(
        previous: Option<Self>,
        (space, session): (&SpaceId, &AgentSessionId),
        (agent, execution): (&Agent, &ExecutionId),
    ) -> Option<Self> {
        if previous
            .as_ref()
            .is_some_and(|previous| previous.execution == *execution)
        {
            return None;
        }
        let files = previous.map(|previous| previous.files).unwrap_or_default();
        Some(Self {
            space: space.clone(),
            session: session.clone(),
            agent: agent.clone(),
            execution: execution.clone(),
            stage: Stage::Reading,
            files,
        })
    }

    /// The position once the agent `execution` that ran `session` as
    /// `agent` ended, over `previous`, what the store holds of the session.
    pub fn after_end(
        previous: Option<Self>,
        (space, session): (&SpaceId, &AgentSessionId),
        (agent, execution): (&Agent, &ExecutionId),
    ) -> Self {
        let files = previous.map(|previous| previous.files).unwrap_or_default();
        Self {
            space: space.clone(),
            session: session.clone(),
            agent: agent.clone(),
            execution: execution.clone(),
            stage: Stage::Ended,
            files,
        }
    }
}

fn key(space: &SpaceId, session: &AgentSessionId) -> Key {
    Key::of(&[space.as_str(), session.as_str()])
}

fn space_key(position: &Position) -> Option<Key> {
    Some(Key::new(position.space.as_str()))
}

/// What usage read of `session` of the space `space`; none before its
/// first reading or end.
pub(crate) fn of(state: &State, space: &SpaceId, session: &AgentSessionId) -> Option<Position> {
    state.get::<PositionKind>(&key(space, session)).cloned()
}

/// The sessions of the space `space` whose reading has not finished.
pub(crate) fn unfinished(state: &State, space: &SpaceId) -> Vec<Position> {
    let positions = state.all::<PositionKind>();
    let of_space = positions.filter(|position| position.space == *space);
    of_space
        .filter(|position| position.stage != Stage::Finished)
        .cloned()
        .collect()
}

/// Record where a reading of a session left it. Refuses a reading that
/// finished a session that another execution resumed meanwhile.
pub(crate) fn record(tx: &Write<'_>, read: Position) -> Result<()> {
    let previous = of(&tx.state(), &read.space, &read.session);
    ensure!(
        !Position::superseded(previous.as_ref(), &read),
        "session {} was resumed while its reading finished it",
        read.session
    );
    let position = Position::after_reading(previous.as_ref(), read);
    tx.put(&PositionWriter::new(), position);
    Ok(())
}

/// Record, in `tx`, that the agent `agent` reported that it runs the
/// session `session` of the space `space` as the execution `execution`, so
/// that readings take the session until they finish it, whatever session
/// the agent reports next.
pub fn record_report(
    tx: &Write<'_>,
    (space, session): (&SpaceId, &AgentSessionId),
    (agent, execution): (&Agent, &ExecutionId),
) {
    let previous = of(&tx.state(), space, session);
    let reported = Position::after_report(previous, (space, session), (agent, execution));
    if let Some(position) = reported {
        tx.put(&PositionWriter::new(), position);
    }
}

/// Record, in `tx`, that the agent `agent`, which ran the session
/// `session` of the space `space` as the execution `execution`, ended, so
/// that a reading finishes the session, also after a crash.
pub fn record_end(
    tx: &Write<'_>,
    (space, session): (&SpaceId, &AgentSessionId),
    (agent, execution): (&Agent, &ExecutionId),
) {
    let previous = of(&tx.state(), space, session);
    let position = Position::after_end(previous, (space, session), (agent, execution));
    tx.put(&PositionWriter::new(), position);
}

#[cfg(test)]
mod tests;
