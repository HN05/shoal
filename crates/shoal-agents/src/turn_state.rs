//! The turn state agents report from their hooks: a status signal for
//! integrations that never notifies, completes, or changes cleanup.
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::{agent_session_ids::AgentSessionId, space_ids::SpaceId};
use shoal_store::Write;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, SystemTime};

use anyhow::{Result, ensure};
use rusqlite::{Connection, OptionalExtension, params};

use crate::{
    Agents,
    agents::hook_reports,
    daemon::{Daemon, Records},
    execution::recovery,
    model::{AgentStatus, Execution},
    process::{
        execution::Processes,
        identity::{AgentTrees, Scan},
    },
    protocol::TurnEnd,
    state::{AgentState, ExecutionState},
    time::UnixTime,
    turn_retry::FailedTurn,
};
use shoal_protocol::space_names::SpaceSelector;

/// The turn the agent of the space `id` is in, as the space counts them,
/// and its execution.
pub fn turn_of(db: &Connection, id: &SpaceId) -> Result<(Option<i64>, Option<ExecutionId>)> {
    Ok(db
        .query_row(
            "SELECT turn,execution_id FROM space_agent_state WHERE space_id=?1",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?
        .unwrap_or_default())
}

pub fn get(db: &Connection, id: &SpaceId) -> Result<Option<AgentStatus>> {
    Ok(db
        .query_row(
            "SELECT state,since,prompt_cache_expires_at FROM space_agent_state
             WHERE space_id=?1",
            [id],
            status,
        )
        .optional()?)
}

/// The last reported state while an agent can still be in it: one reported
/// from outside a tracked execution, or from one that runs. An `unknown`
/// execution may have died with its wrapper or may reattach after a daemon
/// restart, so its state stays recorded and shows again once it runs.
pub fn current(db: &Connection, id: &SpaceId) -> Result<Option<AgentStatus>> {
    Ok(db
        .prepare_cached(
            "SELECT s.state,s.since,s.prompt_cache_expires_at FROM space_agent_state s
             LEFT JOIN executions e ON e.id=s.execution_id
             WHERE s.space_id=?1 AND (s.execution_id IS NULL OR e.state=?2)",
        )?
        .query_row(params![id, ExecutionState::Running], status)
        .optional()?)
}

fn status(row: &rusqlite::Row<'_>) -> rusqlite::Result<AgentStatus> {
    Ok(AgentStatus {
        state: row.get(0)?,
        since: row.get(1)?,
        prompt_cache_expires_at: row.get(2)?,
    })
}

/// A space whose agent is idle.
pub struct Idle {
    pub space: SpaceId,
    /// When it went idle.
    pub since: UnixTime,
    /// The turn generation it is idle in.
    pub turn: i64,
}

/// The spaces whose agent is idle while it can still be, as [`current`]
/// reads it.
pub fn idle(db: &Connection) -> Result<Vec<Idle>> {
    Ok(db
        .prepare(
            "SELECT s.space_id,s.since,s.turn FROM space_agent_state s
             LEFT JOIN executions e ON e.id=s.execution_id
             WHERE s.state=?1 AND (s.execution_id IS NULL OR e.state=?2)",
        )?
        .query_map(params![AgentState::Idle, ExecutionState::Running], |row| {
            Ok(Idle {
                space: row.get(0)?,
                since: row.get(1)?,
                turn: row.get(2)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

/// Whether the agent of the space `id` is still idle in the turn generation
/// `turn`, while it can still be, as [`current`] reads it: no turn started
/// since and no other execution reported.
pub fn idle_in(db: &Connection, id: &SpaceId, turn: i64) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS (SELECT 1 FROM space_agent_state s
             LEFT JOIN executions e ON e.id=s.execution_id
             WHERE s.space_id=?1 AND s.state=?2 AND s.turn=?3
                 AND (s.execution_id IS NULL OR e.state=?4))",
        params![id, AgentState::Idle, turn, ExecutionState::Running],
        |row| row.get(0),
    )?)
}

/// Whether an interrupt ended the last turn of the agent `execution` runs,
/// which leaves it idle without the hook that ends its other turns.
pub fn interrupted(db: &Connection, execution: &ExecutionId) -> Result<bool> {
    Ok(db
        .query_row(
            "SELECT interrupted FROM space_agent_state WHERE execution_id=?1",
            [execution],
            |row| row.get(0),
        )
        .optional()?
        .unwrap_or(false))
}

/// The state the agent `execution` runs reported last, while it lasts.
pub fn reported_by_execution(
    db: &Connection,
    execution: &ExecutionId,
) -> Result<Option<AgentState>> {
    Ok(db
        .query_row(
            "SELECT state FROM space_agent_state WHERE execution_id=?1",
            [execution],
            |row| row.get(0),
        )
        .optional()?)
}

/// The turn state each execution reported last, and whether an interrupt
/// ended its last turn.
pub fn reported_turns(db: &Connection) -> Result<HashMap<ExecutionId, (AgentState, bool)>> {
    Ok(db
        .prepare(
            "SELECT execution_id,state,interrupted FROM space_agent_state
             WHERE execution_id IS NOT NULL",
        )?
        .query_map([], |row| Ok((row.get(0)?, (row.get(1)?, row.get(2)?))))?
        .collect::<rusqlite::Result<_>>()?)
}

/// Every space's last reported state.
pub fn all(db: &Connection) -> Result<Vec<(SpaceId, AgentState)>> {
    Ok(db
        .prepare("SELECT space_id,state FROM space_agent_state")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?)
}

/// The spaces whose agent reports its turn state without an execution, as
/// one Shoal did not launch does.
pub(crate) fn reported_untracked(db: &Connection) -> Result<HashSet<SpaceId>> {
    Ok(db
        .prepare("SELECT space_id FROM space_agent_state WHERE execution_id IS NULL")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// The turn a stopped execution last reported, while its record lasts.
struct StoppedTurn {
    workspace: SpaceId,
    state: AgentState,
    execution: Option<Execution>,
    /// Whether its agent ran a subagent.
    subagent: bool,
}

impl StoppedTurn {
    /// The turn to keep: an idle one counts as working while its agent ran
    /// a subagent, or `scan` finds work of the execution outside its
    /// process group, short of what other executions' `agents` run, as
    /// protection counts it, since that work may start its next turn.
    fn kept(&self, scan: Option<(&Scan, &AgentTrees)>) -> AgentState {
        let in_flight = || {
            self.execution
                .as_ref()
                .zip(scan)
                .is_some_and(|(execution, (scan, agents))| {
                    Processes::runs_outside_group(execution, scan, agents)
                })
        };
        if self.state == AgentState::Idle && (self.subagent || in_flight()) {
            AgentState::Working
        } else {
            self.state
        }
    }
}

fn reported_by(db: &Connection, id: &ExecutionId) -> Result<Option<StoppedTurn>> {
    let reported: Option<(SpaceId, AgentState)> = db
        .query_row(
            "SELECT space_id,state FROM space_agent_state WHERE execution_id=?1",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((workspace, state)) = reported else {
        return Ok(None);
    };
    Ok(Some(StoppedTurn {
        workspace,
        state,
        execution: shoal_store::find_execution(db, id)?,
        subagent: crate::subagents::runs_one(db, id, UnixTime::now())?,
    }))
}

impl Agents {
    /// The turn state the agent of `id` reported last, which a stop's
    /// handoff keeps; unknown when it cannot be read.
    pub async fn reported_turn(&self, id: &ExecutionId) -> Option<AgentState> {
        let execution = id.to_owned();
        let reported = (self.store)
            .read(move |db| reported_by_execution(db, &execution))
            .await;
        reported.unwrap_or_else(|error| {
            crate::log!("turn of execution {id} unreadable: {error:#}");
            None
        })
    }

    /// Keep the state execution `id` last reported in the recovery record it
    /// saved, before the state goes with the execution's record, judged by
    /// `scan` when its processes were scanned. A failure leaves the turn
    /// unknown.
    pub async fn keep_stopped_turn(&self, id: &ExecutionId, scan: Option<&Scan>) {
        let query = id.to_owned();
        let kept = async {
            let reported = self.store.read(move |db| reported_by(db, &query)).await?;
            let Some(turn) = reported else {
                return Ok(());
            };
            let agents = match scan {
                Some(_) => Some(self.agent_trees().await?),
                None => None,
            };
            let scan = scan.zip(agents.as_ref());
            recovery::save_turn(&self.paths, &turn.workspace, id, turn.kept(scan))
        }
        .await;
        if let Err(error) = kept {
            crate::log!("turn state of stopped execution {id} not kept: {error:#}");
        }
    }

    /// Record the state reported from `execution`, which goes with the
    /// execution's record, and the agent `session` it reports for resuming it.
    /// `made` is when the hook made the report, from which a late report
    /// counts. A report with `turn_end` ends a turn, as [`Self::end_turn`]
    /// records it. Repeating the current report writes nothing, since hooks
    /// repeat it after every tool call, and a repeated state keeps its start.
    #[expect(
        clippy::too_many_arguments,
        reason = "the fields of the state report, beside the daemon"
    )]
    pub async fn report_agent_state(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        state: AgentState,
        execution: Option<ExecutionId>,
        session: Option<AgentSessionId>,
        turn_end: Option<TurnEnd>,
        made: Option<SystemTime>,
    ) -> Result<AgentStatus> {
        let _order = self.report_order(daemon, selector).await?;
        if !self.newest_report(daemon, selector, made).await? {
            return self.recorded_status(daemon, selector, state).await;
        }
        match turn_end {
            Some(turn_end) => {
                self.end_turn(daemon, selector, execution, session, turn_end, made)
                    .await
            }
            None => {
                let ending = TurnEnding::default();
                self.record_agent_state(daemon, selector, state, execution, session, ending, made)
                    .await
            }
        }
    }

    /// Whether a report its hook `made` for the space `selector` names is
    /// newer than every report recorded for it, as one without a time is:
    /// a report made before one recorded already, which arrives late, is
    /// left out with all it would change.
    async fn newest_report(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        made: Option<SystemTime>,
    ) -> Result<bool> {
        let Some(made) = made else {
            return Ok(true);
        };
        let space = daemon.spaces().space(selector).await?;
        // A report a hook still sends, made later, may be recorded already
        // without a mark yet, as across a daemon restart.
        let sending = hook_reports::sending(&self.paths, &space.id)?;
        if sending.is_some_and(|sending| sending > made) {
            return Ok(false);
        }
        self.latest_report(&space.id, made).await
    }

    /// The state recorded for the space `selector` names, or `state`, as a
    /// report leaves it that is not recorded.
    async fn recorded_status(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        state: AgentState,
    ) -> Result<AgentStatus> {
        let id = daemon.spaces().space(selector).await?.id.to_owned();
        let recorded = self.store.read(move |db| get(db, &id)).await?;
        Ok(recorded.unwrap_or_else(|| unrecorded(state, UnixTime::now())))
    }

    /// Hold the order of the state reports of the space `selector` names
    /// until the guard drops, so that a report that arrives late and is
    /// found the newest stays so while it and what it changes are recorded.
    pub(crate) async fn report_order(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
    ) -> Result<tokio::sync::OwnedMutexGuard<()>> {
        let space = daemon.spaces().space(selector).await?;
        Ok(self.report_times.order(&space.id).await)
    }

    /// Record that the agent reporting from `execution` ended a turn and is
    /// idle, its prompt cache expiring the lifetime of its AI tool from now,
    /// and post the turn's final message in the thread it marked, for a
    /// report made at `made`, as [`Self::record_agent_state`] takes it,
    /// while the caller holds the space's [`Self::report_order`].
    pub(crate) async fn end_turn(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        execution: Option<ExecutionId>,
        session: Option<AgentSessionId>,
        turn_end: TurnEnd,
        made: Option<SystemTime>,
    ) -> Result<AgentStatus> {
        let ending = TurnEnding {
            prompt_cache: Some(
                self.prompt_cache(daemon, selector, execution.as_ref(), &turn_end)
                    .await,
            ),
            ..TurnEnding::ended()
        };
        (daemon
            .turns()
            .end_marked_turn(selector, execution.as_ref(), turn_end.final_message))
        .await;
        self.record_agent_state(
            daemon,
            selector,
            AgentState::Idle,
            execution,
            session,
            ending,
            made,
        )
        .await
    }

    /// Record the turn a wake hook starts for the agent `execution` runs,
    /// or a chat's agent without one, unless a stop of the agent came first:
    /// the hook then keeps the update for the agent's restore. Whether the
    /// turn starts.
    pub async fn start_woken_turn(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        execution: Option<ExecutionId>,
    ) -> Result<bool> {
        let _order = self.report_order(daemon, selector).await?;
        // A protection stop is decided against the turn in the transaction
        // that would record it; others show only on the agent's connection.
        if let Some(id) = &execution
            && self.agent_stopping(id).await
        {
            return Ok(false);
        }
        let recorded = self
            .take_agent_state(
                daemon,
                selector,
                AgentState::Working,
                execution.clone(),
                None,
                TurnEnding {
                    woken: true,
                    ..TurnEnding::default()
                },
                None,
            )
            .await?;
        // A stopped agent, or a chat whose save came first, in the
        // transaction that would have recorded the turn, takes no report:
        // the update that woke its hook, such as the one a blocked agent's
        // stop leaves, waits for its restore.
        Ok(recorded.is_some())
    }

    /// Record that an interrupt ended the turn of the agent reporting from
    /// `execution`, which leaves it idle without the hook that ends its
    /// other turns.
    pub async fn end_interrupted_turn(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        execution: Option<ExecutionId>,
    ) -> Result<AgentStatus> {
        let _order = self.report_order(daemon, selector).await?;
        let ending = TurnEnding {
            interrupted: true,
            prompt_cache: Some(
                self.prompt_cache(daemon, selector, execution.as_ref(), &TurnEnd::default())
                    .await,
            ),
            ..TurnEnding::ended()
        };
        self.record_agent_state(
            daemon,
            selector,
            AgentState::Idle,
            execution,
            None,
            ending,
            None,
        )
        .await
    }

    /// How long the prompt cache of the agent in the space `selector` names
    /// lives after the turn `turn_end` reports: as its AI tool resolves
    /// there, or as reported for an agent without one, else the default
    /// lifetime.
    async fn prompt_cache(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        execution: Option<&ExecutionId>,
        turn_end: &TurnEnd,
    ) -> Duration {
        let reported = turn_end.prompt_cache_secs.map(Duration::from_secs);
        match self.agent_tool(daemon, selector, execution).await {
            Some(tool) => tool.prompt_cache(reported),
            None => reported.unwrap_or(crate::ai::DEFAULT_PROMPT_CACHE),
        }
    }

    /// The AI tool of the agent `execution` runs in the space `selector`
    /// names, else of the space's agent, as the space's settings resolve it.
    async fn agent_tool(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        execution: Option<&ExecutionId>,
    ) -> Option<crate::ai::Tool> {
        let space = daemon.spaces().space(selector).await.ok()?;
        let agent = match execution {
            Some(execution) => self.agent_name(execution).await?,
            None => daemon.spaces().agent_of(&space.id).await.ok()??,
        };
        let mut tools = daemon.settings().space_settings(&space).await.ok()?.tools;
        tools.remove(agent.name())
    }

    /// Record `state` as [`Self::report_agent_state`] does, for a report that
    /// `ending` says how it ends the agent's turn, while the caller holds
    /// the space's [`Self::report_order`]. A report that arrives late, from
    /// a hook that could not send it, counts from when it was `made`.
    #[expect(
        clippy::too_many_arguments,
        reason = "the fields of the state report, beside the daemon"
    )]
    pub(crate) async fn record_agent_state(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        state: AgentState,
        execution: Option<ExecutionId>,
        session: Option<AgentSessionId>,
        ending: TurnEnding,
        made: Option<SystemTime>,
    ) -> Result<AgentStatus> {
        let taken = (self
            .take_agent_state(daemon, selector, state, execution, session, ending, made))
        .await?;
        Ok(taken.unwrap_or_else(|| unrecorded(state, UnixTime::now())))
    }

    /// [`Self::record_agent_state`], returning the status the space takes,
    /// or none when it takes no report, as a chat that stopped.
    #[expect(
        clippy::too_many_arguments,
        reason = "the fields of the state report, beside the daemon"
    )]
    async fn take_agent_state(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        state: AgentState,
        execution: Option<ExecutionId>,
        session: Option<AgentSessionId>,
        ending: TurnEnding,
        made: Option<SystemTime>,
    ) -> Result<Option<AgentStatus>> {
        let space = daemon.spaces().space(selector).await?;
        if let Some(session) = session {
            (self.record_agent_session(&space.id, execution.as_ref(), session)).await?;
        }
        let made = made.unwrap_or_else(SystemTime::now);
        // A late turn's prompt cache, too, lives from when the turn ended.
        let at = UnixTime::from_system_time(made);
        let report = Report {
            space: space.id.to_owned(),
            state,
            execution,
            at,
            prompt_cache_expires_at: ending.prompt_cache.map(|lifetime| at + lifetime),
            failed: ending.failed,
            interrupted: ending.interrupted_after(state),
            woken: ending.woken,
        };
        let records = self.records.clone();
        let saved = (self.store)
            .write(move |tx| save(tx, &*records, &report))
            .await?;
        self.report_times.arrived(&space.id, made);
        let Some((status, changed)) = saved else {
            return Ok(None);
        };
        if changed {
            self.signals.agent_changed();
        }
        Ok(Some(status))
    }

    /// Record the agent `session` reported in the space `id` as the session
    /// of the agent `execution` runs, for resuming it, and as the one a
    /// handoff to that agent's tool started; a report without an execution
    /// runs no agent of the space's.
    async fn record_agent_session(
        &self,
        id: &SpaceId,
        execution: Option<&ExecutionId>,
        session: AgentSessionId,
    ) -> Result<()> {
        ensure!(
            recovery::valid_session(session.as_str()),
            "invalid agent session ID"
        );
        // A subscription follows the session, which the store leaves out.
        if let Some(execution) = execution
            && recovery::save_session(&self.paths, id, execution, &session)?
        {
            let (space, execution) = (id.to_owned(), execution.to_owned());
            (self.store)
                .write(move |tx| {
                    shoal_store::agent_handoffs::started(tx, &space, &execution, &session)
                })
                .await?;
            self.signals.agent_changed();
        }
        Ok(())
    }

    /// Record the turn `failed` ended as reported from `execution`, as its
    /// hook `made` the report, which leaves the agent idle and may retry
    /// the turn. The retry is scheduled
    /// first, since the agent going idle finishes a delivered one.
    #[expect(
        clippy::too_many_arguments,
        reason = "the fields of the state report, beside the daemon"
    )]
    pub async fn report_turn_failure(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        failed: FailedTurn,
        execution: Option<ExecutionId>,
        session: Option<AgentSessionId>,
        turn_end: TurnEnd,
        made: Option<SystemTime>,
    ) -> Result<AgentStatus> {
        let _order = self.report_order(daemon, selector).await?;
        if !self.newest_report(daemon, selector, made).await? {
            return self
                .recorded_status(daemon, selector, AgentState::Idle)
                .await;
        }
        self.fail_turn(daemon, selector, failed, execution, session, turn_end, made)
            .await
    }

    /// [`Self::report_turn_failure`] for a report made at `made`, as
    /// [`Self::record_agent_state`] takes it, while the caller holds the
    /// space's [`Self::report_order`].
    #[expect(
        clippy::too_many_arguments,
        reason = "the fields of the state report, beside the daemon"
    )]
    pub(crate) async fn fail_turn(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        failed: FailedTurn,
        execution: Option<ExecutionId>,
        session: Option<AgentSessionId>,
        turn_end: TurnEnd,
        made: Option<SystemTime>,
    ) -> Result<AgentStatus> {
        if let Some(execution) = &execution {
            self.retry_failed_turn(daemon, selector, failed, execution)
                .await;
        }
        let ending = TurnEnding {
            failed: true,
            prompt_cache: Some(
                self.prompt_cache(daemon, selector, execution.as_ref(), &turn_end)
                    .await,
            ),
            ..TurnEnding::ended()
        };
        self.record_agent_state(
            daemon,
            selector,
            AgentState::Idle,
            execution,
            session,
            ending,
            made,
        )
        .await
    }
}

/// How a report ends the agent's turn: whether it ends one, whether a
/// failure or an interrupt ended it, and how long its prompt cache lives
/// after it, or whether a wake hook starts the turn it reports. A report
/// that ends no turn has none of the former.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct TurnEnding {
    woken: bool,
    ends: bool,
    failed: bool,
    interrupted: bool,
    prompt_cache: Option<Duration>,
}

impl TurnEnding {
    fn ended() -> Self {
        Self {
            ends: true,
            ..Self::default()
        }
    }

    /// Whether the agent idles after an interrupt once it reports `state`
    /// so: a turn that starts or ends says, while a report that the agent
    /// is still idle, such as Claude Code's notice of a waiting prompt,
    /// leaves it as it was.
    fn interrupted_after(self, state: AgentState) -> Option<bool> {
        (self.ends || state != AgentState::Idle).then_some(self.interrupted)
    }
}

/// The status of a report for a space that takes none, such as a chat
/// whose agent stopped before the report arrived, which is not recorded.
fn unrecorded(state: AgentState, now: UnixTime) -> AgentStatus {
    AgentStatus {
        state,
        since: now,
        prompt_cache_expires_at: None,
    }
}

/// A state report as the store records it.
struct Report {
    space: SpaceId,
    state: AgentState,
    execution: Option<ExecutionId>,
    /// When it was made, which is when it arrived unless a hook could not
    /// send it.
    at: UnixTime,
    prompt_cache_expires_at: Option<UnixTime>,
    /// Whether a failure ended the agent's turn.
    failed: bool,
    /// Whether an interrupt ended it, when the report says.
    interrupted: Option<bool>,
    /// Whether a wake hook starts the turn it reports.
    woken: bool,
}

impl Report {
    /// Whether the report starts a turn after the space's `previous` one:
    /// a woken turn, a working agent that was idle or waiting, or the first
    /// report of another execution, which a decision made for the previous
    /// one must tell apart too.
    fn starts_turn(&self, previous: Option<&Recorded>) -> bool {
        let Some(previous) = previous else {
            return true;
        };
        self.woken
            || previous.execution != self.execution
            || (self.state == AgentState::Working && previous.state != AgentState::Working)
    }
}

/// The state a space recorded last, and the execution that reported it.
struct Recorded {
    state: AgentState,
    execution: Option<ExecutionId>,
}

fn recorded(db: &Connection, id: &SpaceId) -> Result<Option<Recorded>> {
    Ok(db
        .query_row(
            "SELECT state,execution_id FROM space_agent_state WHERE space_id=?1",
            [id],
            |row| {
                Ok(Recorded {
                    state: row.get(0)?,
                    execution: row.get(1)?,
                })
            },
        )
        .optional()?)
}

/// Record `report` with the turn retries it settles and the sleep a turn it
/// starts ends, in one transaction: the state it leaves and whether it
/// changed it, or `None` when its space takes no report by then, or its
/// agent no turn since Shoal decided to stop it.
fn save(
    tx: &Write<'_>,
    records: &dyn Records,
    report: &Report,
) -> Result<Option<(AgentStatus, bool)>> {
    if !takes_report(tx, &report.space)? {
        return Ok(None);
    }
    let recorded = recorded(tx, &report.space)?;
    let starts = report.starts_turn(recorded.as_ref());
    if starts && report.state == AgentState::Working && stopped(tx, report)? {
        return Ok(None);
    }
    let changed = write_state(tx, report, starts)?;
    let previous = recorded.map(|recorded| recorded.state);
    crate::turn_retry::follow_state(tx, &report.space, report.state)?;
    crate::idle_wakes::sleep::follow_state(tx, &report.space, previous, report.state)?;
    crate::engagement::follow_state(tx, &report.space, previous, report.state, report.at)?;
    crate::oom_kills::follow_state(tx, &report.space, previous, report.state, report.failed)?;
    if report.state == AgentState::Idle {
        // No hook reports the end of a command an idle agent left.
        records.changes().end_commands(tx, &report.space)?;
    }
    if !report.failed {
        let execution = report.execution.as_ref();
        crate::turn_retry::unretried::follow_state(tx, execution, previous, report.state)?;
    }
    let status = get(tx, &report.space)?.expect("agent state was just recorded");
    Ok(Some((status, changed)))
}

/// Whether Shoal decided to stop the agent `report` comes from, whose turn
/// then waits for its restore.
fn stopped(db: &Connection, report: &Report) -> Result<bool> {
    match &report.execution {
        Some(execution) => crate::control::stop_recorded(db, execution),
        None => Ok(false),
    }
}

/// Whether the space `id` takes a state report: a workspace, or a chat
/// whose agent runs. A chat's stop or removal clears its state, so a report
/// checked against the chat before either would otherwise outlive it.
fn takes_report(db: &Connection, id: &SpaceId) -> Result<bool> {
    Ok(shoal_store::spaces::is_workspace(db, id)?
        || shoal_store::exists(db, "SELECT 1 FROM executions WHERE space_id=?1", [id])?)
}

/// Write `report` over the space's last one, keeping a repeated state's start.
/// An idle agent's prompt cache expires as a turn just ended says, keeps its
/// expiry while the same execution stays idle, and has none otherwise. A report
/// that `starts` a turn counts it in the space's turn generation. An interrupt
/// stays with the execution whose turn it ended. Returns whether anything
/// changed.
fn write_state(db: &Write<'_>, report: &Report, starts: bool) -> Result<bool> {
    let changed = db.execute(
        "INSERT INTO space_agent_state
             (space_id,state,execution_id,since,prompt_cache_expires_at,turn,interrupted)
         VALUES (?1,?2,?3,?4,?5,
             COALESCE((SELECT turn FROM space_turns WHERE space_id=?1),0)+1,
             COALESCE(?7,0))
         ON CONFLICT(space_id) DO UPDATE SET
             since=CASE WHEN state=excluded.state THEN since ELSE excluded.since END,
             prompt_cache_expires_at=CASE
                 WHEN excluded.state IS NOT 'idle' THEN NULL
                 WHEN excluded.prompt_cache_expires_at IS NOT NULL
                     THEN excluded.prompt_cache_expires_at
                 WHEN state=excluded.state AND execution_id IS excluded.execution_id
                     THEN prompt_cache_expires_at
             END,
             turn=turn+?6,
             interrupted=CASE WHEN execution_id IS excluded.execution_id
                 THEN COALESCE(?7,interrupted) ELSE COALESCE(?7,0) END,
             state=excluded.state,execution_id=excluded.execution_id
         WHERE state IS NOT excluded.state
             OR execution_id IS NOT excluded.execution_id
             OR excluded.prompt_cache_expires_at IS NOT NULL
             OR ?6
             OR interrupted IS NOT COALESCE(?7,interrupted)",
        params![
            report.space,
            report.state,
            report.execution,
            report.at,
            report.prompt_cache_expires_at,
            starts,
            report.interrupted,
        ],
    )?;
    Ok(changed > 0)
}

/// The reports tests make, as a hook's request makes them when it arrives.
#[cfg(any(test, feature = "test-support"))]
impl Agents {
    pub async fn set_agent_state(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        state: AgentState,
        execution: Option<ExecutionId>,
        session: Option<AgentSessionId>,
    ) -> Result<AgentStatus> {
        self.report_agent_state(daemon, selector, state, execution, session, None, None)
            .await
    }

    pub async fn end_agent_turn(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        execution: Option<ExecutionId>,
        session: Option<AgentSessionId>,
        turn_end: TurnEnd,
    ) -> Result<AgentStatus> {
        let idle = AgentState::Idle;
        self.report_agent_state(
            daemon,
            selector,
            idle,
            execution,
            session,
            Some(turn_end),
            None,
        )
        .await
    }
}

#[cfg(test)]
mod tests;
