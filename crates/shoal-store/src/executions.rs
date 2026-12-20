//! The executions spaces record, and the reads of them that the subsystems
//! tracking agents share. `shoal-agents` alone writes them.
use std::collections::{BTreeMap, HashMap};

use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId, worktree_ids::WorktreeId};
use shoal_protocol::agent::{Agent, ModelChoice};
use shoal_protocol::config::modes::ModeName;
use shoal_protocol::model::Execution;
use shoal_protocol::processes::Identity;
use shoal_protocol::state::ExecutionState;

use crate::kinds::{Index, Lifecycle, OnRemove, Reference};
use crate::origins::StoredOrigin;
use crate::{Key, State};

crate::stored_record! {
    /// An execution of a space: where its state stands, its processes,
    /// where it runs and the agent it runs. It goes with its space.
    pub RecordedExecutionKind(RecordedExecution) kind executions {
        const REFERENCES: &'static [Reference<RecordedExecution>] = &[SPACE, WORKTREE];
        const INDEXES: &'static [Index<RecordedExecution>] = &[BY_SPACE];
        const LIFECYCLE: Option<Lifecycle<RecordedExecution>> = Some(Lifecycle {
            field: "state",
            state: |execution| execution.state.as_str(),
            moves: MOVES,
        });

        fn key(execution: &RecordedExecution) -> Key {
            Key::new(execution.id.as_str())
        }

        fn space(execution: &RecordedExecution) -> Option<SpaceId> {
            Some(execution.space_id.clone())
        }
    }
    schema = crate::CORE;
    writer = pub ExecutionWriter;
    samples = tests::samples();
}

/// An execution goes with its space.
const SPACE: Reference<RecordedExecution> = Reference::kind::<crate::space_records::SpaceKind>(
    "space",
    |execution| Some(Key::new(execution.space_id.as_str())),
    OnRemove::Cascade,
);

/// An execution whose worktree goes names it no more, so a worktree
/// restored under the same ID finds no execution of the one that went.
const WORKTREE: Reference<RecordedExecution> =
    Reference::kind_cleared::<crate::workspace_records::WorkspaceKind>(
        "worktree",
        |execution| (execution.details.worktree_id.as_ref()).map(|id| Key::new(id.as_str())),
        |execution| {
            let mut cleared = execution.clone();
            cleared.details.worktree_id = None;
            cleared
        },
    );

/// The executions of each space.
const BY_SPACE: Index<RecordedExecution> = Index {
    name: "by_space",
    key: |execution| Some(Key::new(execution.space_id.as_str())),
};

/// The moves an execution's state makes: running while a wrapper reports
/// for it, stopping once the daemon asked it to stop, then through the
/// steps that record its reported exit, and unknown while no wrapper
/// reports for it.
const MOVES: &[(&str, &str)] = {
    use ExecutionState::*;
    &[
        (Running.as_str(), Stopping.as_str()),
        (Running.as_str(), Finished.as_str()),
        (Running.as_str(), Verifying.as_str()),
        (Running.as_str(), Unknown.as_str()),
        (Stopping.as_str(), Finished.as_str()),
        (Stopping.as_str(), Verifying.as_str()),
        (Stopping.as_str(), Unknown.as_str()),
        (Finished.as_str(), StoppingSurvivors.as_str()),
        (Finished.as_str(), Verifying.as_str()),
        (Finished.as_str(), Unknown.as_str()),
        (StoppingSurvivors.as_str(), Verifying.as_str()),
        (StoppingSurvivors.as_str(), Unknown.as_str()),
        (Verifying.as_str(), Unknown.as_str()),
        (Unknown.as_str(), Running.as_str()),
        (Unknown.as_str(), Stopping.as_str()),
    ]
};

/// An execution of the space `space_id`, numbered in the order the
/// executions were recorded.
#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub struct RecordedExecution {
    pub id: ExecutionId,
    pub space_id: SpaceId,
    pub state: ExecutionState,
    pub number: i64,
    #[serde(flatten)]
    pub details: StoredExecution,
}

/// What an execution keeps beside its space and state.
#[derive(Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct StoredExecution {
    /// The worktree it runs in: the one its space works in, or another the
    /// space reaches through its access. None for a chat's or a CI job's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree_id: Option<WorktreeId>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shoal_run: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wrapper: Option<Identity>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub child: Option<Identity>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_id: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<StoredOrigin>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<Agent>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<ModeName>,
    /// Each key its `--permission` narrowing sets, with its value.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub narrowing: BTreeMap<String, String>,
}

impl StoredExecution {
    /// What `execution` keeps beside its space and state, which names no
    /// worktree.
    pub fn of(execution: &Execution) -> Self {
        Self {
            worktree_id: None,
            shoal_run: false,
            wrapper: execution.wrapper.clone(),
            child: execution.child.clone(),
            group_id: execution.group_id,
            origin: execution.origin.as_ref().map(StoredOrigin::of),
            agent: execution.agent.clone(),
            model: execution.model.model.clone(),
            effort: execution.model.effort.clone(),
            mode: execution.mode.clone(),
            narrowing: crate::narrowings::narrowing_keys(&execution.narrowing),
        }
    }
}

impl RecordedExecution {
    /// The record of `execution`, numbered `number`.
    pub fn of(execution: &Execution, number: i64) -> Self {
        Self {
            id: execution.id.clone(),
            space_id: execution.space_id.clone(),
            state: execution.state,
            number,
            details: StoredExecution::of(execution),
        }
    }

    /// The execution this record keeps.
    pub fn execution(&self) -> Result<Execution> {
        let StoredExecution {
            worktree_id: _,
            shoal_run: _,
            wrapper,
            child,
            group_id,
            origin,
            agent,
            model,
            effort,
            mode,
            narrowing,
        } = self.details.clone();
        Ok(Execution {
            id: self.id.clone(),
            space_id: self.space_id.clone(),
            state: self.state,
            wrapper,
            child,
            group_id,
            origin: origin.map(StoredOrigin::origin),
            agent,
            model: ModelChoice { model, effort },
            mode,
            narrowing: crate::narrowings::assigned(narrowing)?,
            stopped: None,
        })
    }
}

/// The record of the execution `id`.
pub fn get<'s>(state: &'s State, id: &ExecutionId) -> Option<&'s RecordedExecution> {
    state.get::<RecordedExecutionKind>(&Key::new(id.as_str()))
}

/// Whether a wrapper reports for the execution `id`, so the daemon knows
/// its state.
pub fn connected(state: &State, id: &ExecutionId) -> bool {
    get(state, id).is_some_and(|execution| execution.state.connected())
}

/// The records of the space `space_id`'s executions, in the order they
/// were recorded.
pub fn of_space<'s>(state: &'s State, space_id: &SpaceId) -> Vec<&'s RecordedExecution> {
    let key = Key::new(space_id.as_str());
    in_order(state.find::<RecordedExecutionKind>(&BY_SPACE, &key))
}

/// Every execution's record, in the order they were recorded.
pub fn all(state: &State) -> Vec<&RecordedExecution> {
    in_order(state.all::<RecordedExecutionKind>())
}

fn in_order<'s>(
    executions: impl Iterator<Item = &'s RecordedExecution>,
) -> Vec<&'s RecordedExecution> {
    let mut executions: Vec<_> = executions.collect();
    executions.sort_by_key(|execution| execution.number);
    executions
}

/// The execution `id`.
pub fn find_execution(state: &State, id: &ExecutionId) -> Result<Option<Execution>> {
    get(state, id).map(RecordedExecution::execution).transpose()
}

/// The executions of the space `space_id`.
pub fn executions(state: &State, space_id: &SpaceId) -> Result<Vec<Execution>> {
    (of_space(state, space_id).into_iter())
        .map(RecordedExecution::execution)
        .collect()
}

/// The wrappers of the recorded executions that run an agent.
pub fn agent_wrappers(state: &State) -> Vec<Identity> {
    (all(state).into_iter())
        .filter(|execution| execution.details.agent.is_some())
        .filter_map(|execution| execution.details.wrapper.clone())
        .collect()
}

/// A recorded execution that runs an agent.
pub struct AgentExecution {
    pub agent: Agent,
    pub state: ExecutionState,
    /// Whether its wrapper runs the agent now, rather than waiting to start
    /// it or to restore one protection stopped.
    pub started: bool,
}

impl AgentExecution {
    /// The agent `recorded` runs, if it runs one.
    fn of(recorded: &RecordedExecution) -> Option<Self> {
        Some(Self {
            agent: recorded.details.agent.clone()?,
            state: recorded.state,
            started: recorded.details.child.is_some(),
        })
    }

    /// How much the execution says about its space's agent: one that
    /// runs, then one not known to, then a wrapper without one.
    fn weight(&self) -> u8 {
        match (self.state, self.started) {
            (ExecutionState::Unknown, _) => 1,
            (_, true) => 2,
            (_, false) => 0,
        }
    }
}

/// The agent execution saying most about each space's agent, by space ID.
pub fn agent_executions(state: &State) -> HashMap<SpaceId, AgentExecution> {
    let mut agents: HashMap<SpaceId, AgentExecution> = HashMap::new();
    for recorded in all(state) {
        let Some(execution) = AgentExecution::of(recorded) else {
            continue;
        };
        match agents.get(&recorded.space_id) {
            Some(known) if known.weight() >= execution.weight() => {}
            _ => {
                agents.insert(recorded.space_id.clone(), execution);
            }
        }
    }
    agents
}

/// The agent execution saying most about the agent of the space `id`, the
/// first recorded of those that say as much.
pub fn agent_execution(state: &State, id: &SpaceId) -> Option<AgentExecution> {
    let executions = of_space(state, id)
        .into_iter()
        .filter_map(AgentExecution::of);
    executions.fold(None, |known, execution| match known {
        Some(known) if known.weight() >= execution.weight() => Some(known),
        _ => Some(execution),
    })
}

/// The executions of the spaces `among` covers.
pub fn executions_among(state: &State, among: &crate::among::Among) -> Result<Vec<Execution>> {
    let mut executions = Vec::new();
    for space in among.ids() {
        executions.extend(self::executions(state, space)?);
    }
    Ok(executions)
}

/// Every recorded execution.
pub fn all_executions(state: &State) -> Result<Vec<Execution>> {
    (all(state).into_iter())
        .map(RecordedExecution::execution)
        .collect()
}

/// Each recorded execution's ID, with the space it runs in.
pub fn execution_spaces(state: &State) -> Vec<(ExecutionId, SpaceId)> {
    (all(state).into_iter())
        .map(|execution| (execution.id.clone(), execution.space_id.clone()))
        .collect()
}

#[cfg(test)]
pub(crate) mod tests;
