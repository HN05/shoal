use crate::follow_ups::{Call, FollowUps};
use shoal_daemon_base::{claims::Claim, signals::Wake};
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::{agent_session_ids::AgentSessionId, space_ids::SpaceId};
use shoal_store::among::Among;
use shoal_store::{State, Write};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, SystemTime};

use anyhow::{Result, ensure};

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
    state::AgentState,
    time::UnixTime,
    turn_retry::FailedTurn,
};
use shoal_protocol::space_names::SpaceSelector;

pub mod store;

use self::store::Recorded;

pub fn turn_of(state: &State, id: &SpaceId) -> (Option<i64>, Option<ExecutionId>) {
    let Some(recorded) = store::recorded(state, id) else {
        return (None, None);
    };
    (Some(store::turn(state, id)), recorded.execution)
}

pub fn get(state: &State, id: &SpaceId) -> Option<AgentStatus> {
    store::recorded(state, id).map(|recorded| status(&recorded))
}

pub fn untracked(state: &State, id: &SpaceId) -> bool {
    untracked_among(state, &Among::new([id])).contains(id)
}

pub fn untracked_among(state: &State, among: &Among) -> HashSet<SpaceId> {
    (reported_untracked(state).into_iter())
        .filter(|space| among.ids().contains(space))
        .collect()
}

/// An `unknown` execution may have died with its wrapper or may reattach after
/// a daemon restart, so its state stays recorded and shows again once it runs.
pub fn current(state: &State, id: &SpaceId) -> Option<AgentStatus> {
    current_among(state, &Among::new([id])).remove(id)
}

pub fn current_among(state: &State, among: &Among) -> HashMap<SpaceId, AgentStatus> {
    let current = store::current_among(state, among).into_iter();
    current
        .map(|(id, recorded)| (id, status(&recorded)))
        .collect()
}

fn status(recorded: &Recorded) -> AgentStatus {
    AgentStatus {
        state: recorded.state,
        since: recorded.since,
        prompt_cache_expires_at: recorded.prompt_cache_expires_at,
    }
}

pub struct Idle {
    pub space: SpaceId,
    pub since: UnixTime,
    pub turn: i64,
}

pub fn idle(state: &State) -> Vec<Idle> {
    let idle = (store::current(state, None).into_iter())
        .filter(|(_, recorded)| recorded.state == AgentState::Idle)
        .map(|(space, recorded)| Idle {
            turn: store::turn(state, &space),
            space,
            since: recorded.since,
        });
    idle.collect()
}

pub(crate) fn untold_failed_wakes(state: &State) -> Vec<(Idle, String)> {
    (idle(state).into_iter())
        .filter_map(|idle| {
            let failed = store::recorded(state, &idle.space)?.failed_wake?;
            (!failed.told).then_some((idle, failed.error))
        })
        .collect()
}

pub fn idle_in(state: &State, id: &SpaceId, turn: i64) -> bool {
    let idle = (store::current(state, Some(id)).iter())
        .any(|(_, recorded)| recorded.state == AgentState::Idle);
    idle && store::turn(state, id) == turn
}

/// It leaves the agent idle without the hook that ends its other turns.
pub fn interrupted(state: &State, execution: &ExecutionId) -> bool {
    store::reported_by(state, execution).is_some_and(|(_, recorded)| recorded.interrupted)
}

pub fn reported_by_execution(state: &State, execution: &ExecutionId) -> Option<AgentState> {
    store::reported_by(state, execution).map(|(_, recorded)| recorded.state)
}

pub fn reported_turns(state: &State) -> HashMap<ExecutionId, (AgentState, bool)> {
    (store::all(state).into_iter())
        .filter_map(|(_, recorded)| {
            Some((recorded.execution?, (recorded.state, recorded.interrupted)))
        })
        .collect()
}

pub fn all(state: &State) -> Vec<(SpaceId, AgentState)> {
    (store::all(state).into_iter())
        .map(|(space, recorded)| (space, recorded.state))
        .collect()
}

pub(crate) fn reported_untracked(state: &State) -> HashSet<SpaceId> {
    (store::all(state).into_iter())
        .filter(|(_, recorded)| recorded.execution.is_none())
        .map(|(space, _)| space)
        .collect()
}

struct StoppedTurn {
    state: AgentState,
    execution: Option<Execution>,
    subagent: bool,
}

impl StoppedTurn {
    /// Work of the execution outside its process group may start its next turn,
    /// so an idle turn with any counts as working, as one with a subagent does.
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

/// Must run before the state goes with the execution's record.
pub fn keep_reported_turn(tx: &Write<'_>, id: &ExecutionId) -> Result<FollowUps> {
    let Some(turn) = reported_by(&tx.state(), id)? else {
        return Ok(FollowUps::default());
    };
    crate::saved_agents::rows::keep_turn(tx, id, turn.kept(None))
}

fn reported_by(state: &State, id: &ExecutionId) -> Result<Option<StoppedTurn>> {
    let Some((_, recorded)) = store::reported_by(state, id) else {
        return Ok(None);
    };
    Ok(Some(StoppedTurn {
        state: recorded.state,
        execution: shoal_store::find_execution(state, id)?,
        subagent: crate::subagents::runs_one(state, id, UnixTime::now()),
    }))
}

impl Agents {
    pub async fn reported_turn(&self, id: &ExecutionId) -> Option<AgentState> {
        reported_by_execution(&self.store.state(), id)
    }

    /// Must run before the state goes with the execution's record. A failure
    /// leaves the turn unknown.
    pub async fn keep_stopped_turn(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        id: &ExecutionId,
        scan: Option<&Scan>,
    ) {
        let kept = async {
            let reported = reported_by(&self.store.state(), id)?;
            let Some(turn) = reported else {
                return Ok(());
            };
            let agents = match scan {
                Some(_) => Some(self.agent_trees().await?),
                None => None,
            };
            let (scan, id) = (scan.zip(agents.as_ref()), id.clone());
            let kept = turn.kept(scan);
            (self.write_saved(daemon, move |tx| {
                Ok(((), crate::saved_agents::rows::keep_turn(tx, &id, kept)?))
            }))
            .await
        }
        .await;
        if let Err(error) = kept {
            crate::log!("turn state of stopped execution {id} not kept: {error:#}");
        }
    }

    /// `made` is when the hook made the report, from which a late report
    /// counts. Repeating the current report writes nothing, since hooks repeat
    /// it after every tool call.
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

    /// A report made before one recorded already, which arrives late, is left
    /// out with all it would change.
    async fn newest_report(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        made: Option<SystemTime>,
    ) -> Result<bool> {
        let Some(made) = made else {
            return Ok(true);
        };
        let id = daemon.spaces().select_space_id(selector).await?;
        // A report a hook still sends, made later, may be recorded already
        // without a mark yet, as across a daemon restart.
        let sending = hook_reports::sending(&self.paths, &id)?;
        if sending.is_some_and(|sending| sending > made) {
            return Ok(false);
        }
        self.latest_report(&id, made).await
    }

    async fn recorded_status(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        state: AgentState,
    ) -> Result<AgentStatus> {
        let id = daemon.spaces().select_space_id(selector).await?;
        let recorded = get(&self.store.state(), &id);
        Ok(recorded.unwrap_or_else(|| unrecorded(state, UnixTime::now())))
    }

    pub(crate) async fn report_order(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
    ) -> Result<Claim> {
        let space = daemon.spaces().select_space_id(selector).await?;
        self.claim_report_order(&space).await
    }

    /// The caller claims the space's [`Self::report_order`].
    pub(crate) async fn end_turn(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        execution: Option<ExecutionId>,
        session: Option<AgentSessionId>,
        turn_end: TurnEnd,
        made: Option<SystemTime>,
    ) -> Result<AgentStatus> {
        if turn_end.interrupted {
            let reported = (execution, session);
            let interrupt = (Interrupt::Reported, &turn_end);
            return (self.record_interrupted_turn(daemon, selector, reported, interrupt, made))
                .await;
        }
        let ending = TurnEnding {
            prompt_cache: Some(
                self.prompt_cache(daemon, selector, execution.as_ref(), &turn_end)
                    .await,
            ),
            ..TurnEnding::ended()
        };
        self.follow_up(
            daemon,
            FollowUps::call(Call::EndTurn(
                selector.clone(),
                execution.clone(),
                turn_end.final_message,
            )),
        )
        .await;
        self.record_ended_turn(daemon, selector, (execution, session), ending, made)
            .await
    }

    async fn record_ended_turn(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        (execution, session): (Option<ExecutionId>, Option<AgentSessionId>),
        ending: TurnEnding,
        made: Option<SystemTime>,
    ) -> Result<AgentStatus> {
        let status = self
            .record_agent_state(
                daemon,
                selector,
                AgentState::Idle,
                execution.clone(),
                session,
                ending,
                made,
            )
            .await?;
        let ended = UnixTime::from_system_time(made.unwrap_or_else(SystemTime::now));
        self.follow_up(
            daemon,
            FollowUps::call(Call::TurnUsage(selector.clone(), execution, ended)),
        )
        .await;
        Ok(status)
    }

    /// Returns whether the turn starts. Where a stop of the agent came first,
    /// the hook keeps the update for the agent's restore.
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

    pub async fn end_interrupted_turn(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        execution: Option<ExecutionId>,
    ) -> Result<AgentStatus> {
        let _order = self.report_order(daemon, selector).await?;
        let reported = (execution, None);
        let interrupt = (Interrupt::Marked, &TurnEnd::default());
        (self.record_interrupted_turn(daemon, selector, reported, interrupt, None)).await
    }

    /// The caller claims the space's [`Self::report_order`].
    async fn record_interrupted_turn(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        (execution, session): (Option<ExecutionId>, Option<AgentSessionId>),
        (interrupt, turn_end): (Interrupt, &TurnEnd),
        made: Option<SystemTime>,
    ) -> Result<AgentStatus> {
        let ending = TurnEnding {
            interrupt: Some(interrupt),
            prompt_cache: Some(
                self.prompt_cache(daemon, selector, execution.as_ref(), turn_end)
                    .await,
            ),
            ..TurnEnding::ended()
        };
        self.record_ended_turn(daemon, selector, (execution, session), ending, made)
            .await
    }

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

    /// The caller claims the space's [`Self::report_order`].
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
        let id = daemon.spaces().select_space_id(selector).await?;
        if let Some(session) = session {
            (self.record_agent_session(daemon, &id, execution.as_ref(), session)).await?;
        }
        let made = made.unwrap_or_else(SystemTime::now);
        // A late turn's prompt cache, too, lives from when the turn ended.
        let at = UnixTime::from_system_time(made);
        let report = Report {
            space: id.to_owned(),
            state,
            execution,
            at,
            prompt_cache_expires_at: ending.prompt_cache.map(|lifetime| at + lifetime),
            failed: ending.failed,
            interrupted: ending.interrupted_after(state),
            woken: ending.woken,
        };
        let records = self.records.clone();
        let (status, follow_ups) = (self.store)
            .write(move |tx| save(tx, &*records, &report))
            .await?;
        self.report_times.arrived(&id, made);
        self.follow_up(daemon, follow_ups).await;
        Ok(status)
    }

    /// A report without an execution runs no agent of the space's.
    async fn record_agent_session(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        id: &SpaceId,
        execution: Option<&ExecutionId>,
        session: AgentSessionId,
    ) -> Result<()> {
        ensure!(
            recovery::valid_session(session.as_str()),
            "invalid agent session ID"
        );
        let Some(execution) = execution else {
            return Ok(());
        };
        let (space, execution) = (id.to_owned(), execution.to_owned());
        let records = self.records.clone();
        let follow_ups = (self.store)
            .write(move |tx| {
                let reported = (space.clone(), execution.clone());
                let key = (&reported.0, &reported.1);
                if !crate::saved_agents::sessions::report(tx, key, &session)? {
                    return Ok(crate::follow_ups::FollowUps::default());
                }
                crate::usage::record_report(tx, records.usage(), (&space, &session), &execution)?;
                record_handoff_session(tx, &space, &execution, &session)
            })
            .await?;
        self.follow_up(daemon, follow_ups).await;
        Ok(())
    }

    /// The retry is scheduled first, since the agent going idle finishes a
    /// delivered one.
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

    /// The caller claims the space's [`Self::report_order`].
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
        self.record_ended_turn(daemon, selector, (execution, session), ending, made)
            .await
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct TurnEnding {
    woken: bool,
    ends: bool,
    failed: bool,
    interrupt: Option<Interrupt>,
    prompt_cache: Option<Duration>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Interrupt {
    /// It marks the agent so that the wrapper wakes it and `shoal resume`
    /// continues the turn.
    Marked,
    /// Such as the user's interrupt key. It leaves the mark as it was: the user
    /// may be typing in the agent's terminal, and the hook also reports Shoal's
    /// own interrupt.
    Reported,
}

impl TurnEnding {
    fn ended() -> Self {
        Self {
            ends: true,
            ..Self::default()
        }
    }

    /// A report that the agent is still idle, such as Claude Code's notice of a
    /// waiting prompt, leaves it as it was.
    fn interrupted_after(self, state: AgentState) -> Option<bool> {
        match self.interrupt {
            Some(Interrupt::Reported) => None,
            interrupt => (self.ends || state != AgentState::Idle)
                .then_some(interrupt == Some(Interrupt::Marked)),
        }
    }
}

fn unrecorded(state: AgentState, now: UnixTime) -> AgentStatus {
    AgentStatus {
        state,
        since: now,
        prompt_cache_expires_at: None,
    }
}

struct Report {
    space: SpaceId,
    state: AgentState,
    execution: Option<ExecutionId>,
    /// When it arrived, unless a hook could not send it.
    at: UnixTime,
    prompt_cache_expires_at: Option<UnixTime>,
    failed: bool,
    interrupted: Option<bool>,
    woken: bool,
}

impl Report {
    /// An idle agent's prompt cache keeps its expiry while the same execution
    /// stays idle. An interrupt stays with the execution whose turn it ended.
    fn recorded_over(&self, recorded: Option<&Recorded>) -> Recorded {
        let same = |recorded: &&Recorded| recorded.execution == self.execution;
        let kept_since = recorded.filter(|recorded| recorded.state == self.state);
        let kept = (recorded.filter(same)).filter(|recorded| recorded.state == self.state);
        let kept_cache = kept.and_then(|recorded| recorded.prompt_cache_expires_at);
        let failed_wake = kept
            .filter(|_| self.state == AgentState::Idle)
            .and_then(|recorded| recorded.failed_wake.clone());
        let prompt_cache_expires_at = match self.state {
            AgentState::Idle => self.prompt_cache_expires_at.or(kept_cache),
            AgentState::Working | AgentState::Waiting => None,
        };
        let interrupted = (self.interrupted)
            .or(recorded.filter(same).map(|recorded| recorded.interrupted))
            .unwrap_or(false);
        Recorded {
            state: self.state,
            execution: self.execution.clone(),
            since: kept_since.map_or(self.at, |recorded| recorded.since),
            prompt_cache_expires_at,
            interrupted,
            failed_wake,
        }
    }

    /// The first report of another execution starts one too, since a decision
    /// made for the previous one must tell them apart.
    fn starts_turn(&self, previous: Option<&Recorded>) -> bool {
        let Some(previous) = previous else {
            return true;
        };
        self.woken
            || previous.execution != self.execution
            || (self.state == AgentState::Working && previous.state != AgentState::Working)
    }
}

/// `None` when its space takes no report by then, or its agent no turn since
/// Shoal decided to stop it.
fn save(
    tx: &Write<'_>,
    records: &dyn Records,
    report: &Report,
) -> Result<(Option<AgentStatus>, FollowUps)> {
    if !takes_report(&tx.state(), &report.space)
        || (report.woken && crate::idle_wakes::sleep::manual(&tx.state(), &report.space))
    {
        return Ok((None, FollowUps::default()));
    }
    let recorded = store::recorded(&tx.state(), &report.space);
    let starts = report.starts_turn(recorded.as_ref());
    if starts && report.state == AgentState::Working && stopped(&tx.state(), report) {
        return Ok((None, FollowUps::default()));
    }
    let changed = write_state(tx, report, recorded.as_ref(), starts)?;
    let previous = recorded.map(|recorded| recorded.state);
    crate::turn_retry::follow_state(tx, &report.space, report.state);
    crate::idle_wakes::sleep::follow_state(tx, &report.space, previous, report.state);
    crate::first_turns::follow_state(tx, &report.space, report.state);
    crate::engagement::follow_state(tx, &report.space, previous, report.state, report.at);
    crate::oom_kills::follow_state(tx, &report.space, previous, report.state, report.failed);
    if report.state == AgentState::Idle {
        // No hook reports the end of a command an idle agent left.
        records.edits().end_commands(tx, &report.space)?;
    }
    if !report.failed {
        let execution = report.execution.as_ref();
        crate::turn_retry::unretried::follow_state(tx, execution, previous, report.state);
    }
    let status = get(&tx.state(), &report.space).expect("agent state was just recorded");
    Ok((Some(status), FollowUps::wake_if(changed, Wake::Agents)))
}

fn record_handoff_session(
    tx: &Write<'_>,
    space: &SpaceId,
    execution: &ExecutionId,
    session: &AgentSessionId,
) -> Result<FollowUps> {
    shoal_store::agent_handoffs::started(tx, space, execution, session)?;
    Ok(FollowUps::wake(Wake::Agents))
}

fn stopped(state: &State, report: &Report) -> bool {
    match &report.execution {
        Some(execution) => crate::control::stop_recorded(state, execution),
        None => false,
    }
}

/// A chat's stop or removal clears its state, so a report checked against the
/// chat before either would otherwise outlive it.
fn takes_report(state: &State, id: &SpaceId) -> bool {
    shoal_store::spaces::has_worktree(state, id)
        || !shoal_store::executions::of_space(state, id).is_empty()
}

fn write_state(
    db: &Write<'_>,
    report: &Report,
    recorded: Option<&Recorded>,
    starts: bool,
) -> Result<bool> {
    if starts {
        store::count_turn(db, &report.space);
    }
    let next = report.recorded_over(recorded);
    let changed = starts || recorded != Some(&next);
    if changed {
        store::put(db, &report.space, &next);
    }
    Ok(changed)
}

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
