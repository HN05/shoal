//! The subagents each tracked agent runs, as its hooks report their starts and
//! stops. A subagent whose stop never arrives counts until the agent's session
//! starts again or its execution ends. Once the proxy of its execution has
//! passed a request of its subagents in the current session, it counts only
//! until none has for [`LOST_AFTER`].
use crate::kind_references::{self, OfExecution};
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
use shoal_protocol::space_names::SpaceSelector;
use shoal_store::kinds::{Index, Reference};
use shoal_store::{Key, State, Write};
use std::collections::{HashMap, HashSet};
use std::time::Duration;

use anyhow::{Result, ensure};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{Agents, daemon::Daemon, protocol::SubagentChange, time::UnixTime};

/// How long a subagent counts after its start and the last request of its
/// agent's subagents through the proxy: generous, since a subagent may run
/// a long tool call without one.
pub const LOST_AFTER: Duration = Duration::from_secs(60 * 60);

/// The longest subagent ID a hook reports.
const MAX_AGENT_ID_LEN: usize = 256;

impl Agents {
    /// Record `change` to the subagents of the agent `execution` runs in
    /// the space `selector` names, at `now`; a report from no execution
    /// counts none, since only an execution's agent is put to sleep.
    pub async fn report_subagent(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        execution: Option<ExecutionId>,
        change: SubagentChange,
        now: UnixTime,
    ) -> Result<()> {
        daemon.spaces().select_space_id(selector).await?;
        let Some(execution) = execution else {
            return Ok(());
        };
        check(&change)?;
        (self.store)
            .write(move |tx| record(tx, &execution, &change, now))
            .await
    }

    /// Record that a request of the subagents of the agent `execution` runs
    /// in the space `selector` names passed its proxy at `at`.
    pub async fn report_subagent_request(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        execution: ExecutionId,
        at: UnixTime,
    ) -> Result<()> {
        let space = daemon.spaces().select_space_id(selector).await?;
        (self.store)
            .write(move |tx| record_request(tx, &space, &execution, at))
            .await
    }
}

/// Refuse `change` when it names a subagent by an ID too long to record.
fn check(change: &SubagentChange) -> Result<()> {
    if let SubagentChange::Started { agent_id } | SubagentChange::Stopped { agent_id } = change {
        ensure!(agent_id.len() <= MAX_AGENT_ID_LEN, "subagent ID too long");
    }
    Ok(())
}

/// Record `change` to the subagents of `execution` at `now`: a start or a
/// stop counts one more, and a session start stops every one that runs and
/// forgets the requests the proxy passed before it, since a restore that
/// starts it may run the agent without that proxy. A change of an execution
/// no longer recorded records nothing.
fn record(
    tx: &Write<'_>,
    execution: &ExecutionId,
    change: &SubagentChange,
    now: UnixTime,
) -> Result<()> {
    if shoal_store::find_execution(&tx.state(), execution)?.is_none() {
        return Ok(());
    }
    let state = tx.state();
    match change {
        SubagentChange::Started { agent_id } | SubagentChange::Stopped { agent_id } => {
            let previous = state.get::<SubagentKind>(&subagent_key(execution, agent_id));
            let previous = (previous.cloned())
                .unwrap_or_else(|| StoredSubagent::unseen(execution, agent_id, now));
            tx.put(&SubagentWriter::new(), counted(previous, change, now));
        }
        SubagentChange::SessionStarted => {
            for subagent in subagents(&state, Some(execution)) {
                if subagent.runs() {
                    tx.put(&SubagentWriter::new(), subagent.stopped());
                }
            }
            tx.remove(&RequestWriter::new(), &Key::new(execution.as_str()));
        }
    }
    Ok(())
}

/// What the subagent counts after `change` at `now`: a start counts one
/// more and keeps the latest start, and a stop counts one more.
fn counted(previous: StoredSubagent, change: &SubagentChange, now: UnixTime) -> StoredSubagent {
    match change {
        SubagentChange::Started { .. } => StoredSubagent {
            started_at: previous.started_at.max(now),
            starts: previous.starts + 1,
            ..previous
        },
        SubagentChange::Stopped { .. } => StoredSubagent {
            stops: previous.stops + 1,
            ..previous
        },
        SubagentChange::SessionStarted => previous,
    }
}

/// Record that a request of the subagents of `execution`, an execution of
/// the space `space`, passed its proxy at `at`, unless a later one did.
fn record_request(
    tx: &Write<'_>,
    space: &SpaceId,
    execution: &ExecutionId,
    at: UnixTime,
) -> Result<()> {
    let recorded = shoal_store::find_execution(&tx.state(), execution)?;
    if recorded.is_none_or(|recorded| recorded.space_id != *space) {
        return Ok(());
    }
    let requests = requests(&tx.state(), Some(execution));
    let at = requests.get(execution).map_or(at, |last| at.max(*last));
    let request = StoredRequest {
        execution_id: execution.clone(),
        at,
    };
    tx.put(&RequestWriter::new(), request);
    Ok(())
}

/// The executions whose agent runs a subagent at `now`.
pub fn running(state: &State, now: UnixTime) -> HashSet<ExecutionId> {
    running_of(state, None, now)
}

/// Whether the agent of execution `id` runs a subagent at `now`.
pub fn runs_one(state: &State, id: &ExecutionId, now: UnixTime) -> bool {
    running_of(state, Some(id), now).contains(id)
}

/// The executions, of all or only `execution`, whose agent runs a subagent
/// at `now`.
fn running_of(
    state: &State,
    execution: Option<&ExecutionId>,
    now: UnixTime,
) -> HashSet<ExecutionId> {
    let requests = requests(state, execution);
    let since = now - LOST_AFTER;
    (subagents(state, execution).into_iter())
        .filter(|subagent| subagent.counts(requests.get(&subagent.execution_id).copied(), since))
        .map(|subagent| subagent.execution_id.clone())
        .collect()
}

shoal_store::stored_record! {
    /// How often a subagent of an execution's agent started and stopped,
    /// and when it last started.
    pub(crate) SubagentKind(StoredSubagent) kind execution_subagents {
        const REFERENCES: &'static [Reference<StoredSubagent>] = &[kind_references::execution()];
        const INDEXES: &'static [Index<StoredSubagent>] = &[SUBAGENTS_BY_EXECUTION];

        fn key(subagent: &StoredSubagent) -> Key {
            subagent_key(&subagent.execution_id, &subagent.agent_id)
        }
    }
    schema = crate::SCHEMA;
    writer = SubagentWriter;
    samples = vec![StoredSubagent {
        execution_id: "agent".into(),
        agent_id: "subagent-1".into(),
        started_at: UnixTime::from_seconds(1_795_721_037),
        starts: 2,
        stops: 1,
    }];
}

/// The subagents of each execution.
const SUBAGENTS_BY_EXECUTION: Index<StoredSubagent> = Index {
    name: "by_execution",
    key: |subagent| Some(Key::new(subagent.execution_id.as_str())),
};

fn subagent_key(execution: &ExecutionId, agent_id: &str) -> Key {
    Key::of(&[execution.as_str(), agent_id])
}

shoal_store::stored_record! {
    /// When the proxy of an execution last passed a request of its agent's
    /// subagents.
    pub(crate) RequestKind(StoredRequest) kind execution_subagent_requests {
        const REFERENCES: &'static [Reference<StoredRequest>] = &[kind_references::execution()];

        fn key(request: &StoredRequest) -> Key {
            Key::new(request.execution_id.as_str())
        }
    }
    schema = crate::SCHEMA;
    writer = RequestWriter;
    samples = vec![StoredRequest {
        execution_id: "agent".into(),
        at: UnixTime::from_seconds(1_795_721_037),
    }];
}

/// A subagent's record.
#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredSubagent {
    execution_id: ExecutionId,
    agent_id: String,
    started_at: UnixTime,
    starts: u32,
    stops: u32,
}

impl OfExecution for StoredSubagent {
    fn execution_id(&self) -> &ExecutionId {
        &self.execution_id
    }
}

impl StoredSubagent {
    /// The subagent `agent_id` of `execution` before its first start or
    /// stop, reported at `now`.
    fn unseen(execution: &ExecutionId, agent_id: &str, now: UnixTime) -> Self {
        Self {
            execution_id: execution.clone(),
            agent_id: agent_id.to_owned(),
            started_at: now,
            starts: 0,
            stops: 0,
        }
    }

    /// Whether it started more often than it stopped.
    fn runs(&self) -> bool {
        self.starts > self.stops
    }

    /// It, with every start stopped.
    fn stopped(&self) -> Self {
        Self {
            stops: self.starts,
            ..self.clone()
        }
    }

    /// Whether it counts as running at a time [`LOST_AFTER`] after `since`:
    /// unless the proxy has passed none of its agent's subagents' requests,
    /// once `last_request`, it started or one passed since.
    fn counts(&self, last_request: Option<UnixTime>, since: UnixTime) -> bool {
        self.runs() && last_request.is_none_or(|request| self.started_at.max(request) > since)
    }
}

/// A request's record.
#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredRequest {
    execution_id: ExecutionId,
    at: UnixTime,
}

impl OfExecution for StoredRequest {
    fn execution_id(&self) -> &ExecutionId {
        &self.execution_id
    }
}

/// The recorded subagents, of every execution or only `execution`.
fn subagents<'s>(state: &'s State, execution: Option<&ExecutionId>) -> Vec<&'s StoredSubagent> {
    match execution {
        Some(execution) => {
            let key = Key::new(execution.as_str());
            state
                .find::<SubagentKind>(&SUBAGENTS_BY_EXECUTION, &key)
                .collect()
        }
        None => state.all::<SubagentKind>().collect(),
    }
}

/// When the proxy last passed a request of each execution's subagents, of
/// every execution or only `execution`.
fn requests(state: &State, execution: Option<&ExecutionId>) -> HashMap<ExecutionId, UnixTime> {
    (state.all::<RequestKind>())
        .filter(|request| execution.is_none_or(|execution| request.execution_id == *execution))
        .map(|request| (request.execution_id.clone(), request.at))
        .collect()
}

#[cfg(test)]
mod tests;
