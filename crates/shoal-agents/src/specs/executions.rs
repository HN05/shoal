use std::collections::VecDeque;

use anyhow::{Context, Result, bail, ensure};
use shoal_core::test_support::replay::{Action, Picks, Replay};

use crate::control::Pause;
use crate::executions::ExecutionKind;
use crate::executions::StopRequest;
use crate::executions::decide::exit::{self, EndKind, ExitRecords, Reported};
use crate::executions::decide::{
    self, Connection, EarlierPause, End, Event, Execution, Exit, PauseReport, Phase, Records,
    RestartStep, Resumed, SavedStop, Settled, StartedChild, Step, Wait,
};
use crate::executions::lifecycle::decide as lifecycle;
use crate::protocol::Control;
use crate::restarts::steps::RestartState;
use crate::saved_agents::pauses::{self, Halt, Paused};
use crate::state::ExecutionState;

mod spec;

use spec::{Spec, Wrapper};

const EXECUTION: Execution = Execution {
    kind: ExecutionKind::Command,
    agent: true,
    recover: true,
    reattach: true,
    hears_restore_waits: true,
};

pub fn replay() -> Replay<Code, Spec> {
    Replay::new(Code::default, observe, actions())
}

pub fn actions() -> [(&'static str, Action<Code>); 17] {
    [
        ("init", init),
        ("requestStop", request_stop),
        ("deliverStop", deliver_stop),
        ("pauses", pauses),
        ("resumes", resumes),
        ("stopCrossesExit", stop_crosses_exit),
        ("commandExits", command_exits),
        ("reportExit", report_exit),
        ("stopSurvivors", stop_survivors),
        ("verify", verify),
        ("complete", complete),
        ("daemonRestarts", daemon_restarts),
        ("reattach", reattach),
        ("reattachPaused", reattach_paused),
        ("wrapperLost", wrapper_lost),
        ("endUnrecorded", end_unrecorded),
        ("markUnrecorded", mark_unrecorded),
    ]
}

#[derive(Debug, Clone)]
pub struct Code {
    recorded: Option<ExecutionState>,
    stop: Option<StopRequest>,
    restart: Option<RestartState>,
    saved: SavedStop,
    connection: Option<Connection>,
    /// `true` when the exit ends its agent for a stop.
    reported: Option<(Exit, bool)>,
    wrapper: Wrapper,
    ended: Option<EndKind>,
    unrecorded: bool,
}

impl Default for Code {
    fn default() -> Self {
        Self {
            recorded: None,
            stop: None,
            restart: None,
            saved: SavedStop::None,
            connection: None,
            reported: None,
            wrapper: Wrapper::Ended,
            ended: None,
            unrecorded: false,
        }
    }
}

fn observe(code: &Code) -> Spec {
    Spec {
        phase: code.recorded.map_or(spec::Phase::Gone, phase),
        stop_recorded: code.stop.is_some(),
        wrapper: code.wrapper,
        connected: code.connection.is_some(),
        connection_stop: code.connection_stop(),
        stop_reached: code.saved == SavedStop::Paused,
        ended: match code.ended {
            None => spec::End::NotEnded,
            Some(EndKind::Stopped { .. }) => spec::End::Stopped,
            Some(EndKind::Exited { .. }) => spec::End::Exited,
        },
        unrecorded: code.unrecorded,
    }
}

fn phase(recorded: ExecutionState) -> spec::Phase {
    match recorded {
        ExecutionState::Running => spec::Phase::Running,
        ExecutionState::Stopping => spec::Phase::Stopping,
        ExecutionState::Finished => spec::Phase::Finished,
        ExecutionState::StoppingSurvivors => spec::Phase::StoppingSurvivors,
        ExecutionState::Verifying => spec::Phase::Verifying,
        ExecutionState::Unknown => spec::Phase::Unknown,
    }
}

impl Code {
    fn records(&self) -> Records {
        Records {
            stop: self.stop.clone(),
            restart: self.restart,
            saved: self.saved,
            tracked: Some(None),
            recovery_enabled: true,
            ..Records::default()
        }
    }

    fn connection_stop(&self) -> bool {
        let Some(connection) = self.connection.clone() else {
            return false;
        };
        let finished = finished();
        let decision = decide::decide(&EXECUTION, connection, &self.records(), finished);
        matches!(decision.end, Some(End::Finished { stopped: true, .. }))
    }

    fn connect(&mut self, event: Event) -> Result<Vec<Control>> {
        ensure!(self.reported.is_none(), "the connection ended");
        let mut sent = Vec::new();
        let mut events = VecDeque::from([event]);
        while let Some(event) = events.pop_front() {
            let connection = self
                .connection
                .take()
                .context("the wrapper is not connected")?;
            let decision = decide::decide(&EXECUTION, connection, &self.records(), event);
            self.connection = Some(decision.connection);
            for step in decision.steps {
                events.extend(self.run(step, &mut sent)?);
            }
            match decision.end {
                None => {}
                Some(End::Finished { exit, stopped }) => self.reported = Some((exit, stopped)),
                Some(end) => bail!("the connection ended as {end:?}"),
            }
        }
        Ok(sent)
    }

    fn run(&mut self, step: Step, sent: &mut Vec<Control>) -> Result<Option<Event>> {
        let result = match step {
            Step::Send(control) | Step::Tell(control) => {
                sent.push(control);
                None
            }
            Step::Resume(_) => Some(Event::Started(child(true))),
            Step::AcknowledgeStart { child, .. } => {
                self.record_start(&child);
                Some(Event::Acknowledged(Ok(())))
            }
            Step::SaveAgent { halt, .. } => Some(self.save_agent(&halt)),
            Step::Settle => Some(Event::Settled(Ok(Settled {
                in_place: true,
                change: None,
            }))),
            Step::ResumeRestarted { .. } => Some(Event::Resumed(Ok(Some(Resumed {
                ports: Vec::new(),
                narrowing: None,
                saved: None,
            })))),
            Step::FailRestart { .. } => {
                self.restart = None;
                None
            }
            Step::Prove { .. } => None,
            Step::Hold(_) | Step::RecordPause { .. } | Step::Checkpoint | Step::Log(_) => None,
            step => bail!("the replay runs no effect for {step:?}"),
        };
        Ok(result)
    }

    fn record_start(&mut self, child: &StartedChild) {
        if child.restored {
            self.saved = SavedStop::None;
            self.restart = None;
        }
    }

    fn save_agent(&mut self, halt: &Halt) -> Event {
        self.saved = SavedStop::Paused;
        let paused = Paused {
            restores: true,
            wrapper_known: true,
        };
        Event::AgentSaved(Ok(pauses::decide(halt, paused).restorer))
    }

    fn complete_step(&mut self, step: ExecutionState) -> Result<()> {
        let sources = lifecycle::completion_sources(step).context("no completion step")?;
        let recorded = self.recorded.context("the execution is forgotten")?;
        ensure!(
            sources.contains(&recorded),
            "{step} does not follow {recorded}"
        );
        self.recorded = Some(step);
        Ok(())
    }

    fn reattach(&mut self) -> Result<Option<StopRequest>> {
        ensure!(
            self.recorded == Some(ExecutionState::Unknown),
            "only an unknown execution reattaches"
        );
        self.recorded = Some(lifecycle::reattached(self.stop.is_some()));
        Ok(self.stop.clone())
    }

    fn connection_phase(&self) -> Option<&Phase> {
        self.connection.as_ref().map(|connection| &connection.phase)
    }

    fn reported(&self) -> Result<(&Connection, Reported<'_>)> {
        let (exit, stopped) = self.reported.as_ref().context("no exit was reported")?;
        let connection = self
            .connection
            .as_ref()
            .context("the wrapper is not connected")?;
        let stopped = *stopped;
        Ok((connection, Reported::Exit { exit, stopped }))
    }
}

fn finished() -> Event {
    Event::Finished {
        code: 0,
        error: None,
        memory: None,
    }
}

fn child(restored: bool) -> StartedChild {
    StartedChild {
        account: None,
        child: None,
        group_id: 1,
        restored,
        restored_from: Vec::new(),
        reports_status: false,
    }
}

fn init(code: &mut Code, _: &Picks) -> Result<()> {
    *code = Code {
        recorded: Some(ExecutionState::Running),
        connection: Some(Connection::registered()),
        wrapper: Wrapper::Runs,
        ..Code::default()
    };
    code.connect(Event::Started(child(false)))?;
    Ok(())
}

fn request_stop(code: &mut Code, _: &Picks) -> Result<()> {
    match lifecycle::stop(code.recorded) {
        lifecycle::Stop::Record => {
            code.recorded = Some(ExecutionState::Stopping);
            code.stop = Some(StopRequest::manual());
            Ok(())
        }
        other => bail!("the stop decides {other:?}"),
    }
}

fn deliver_stop(code: &mut Code, _: &Picks) -> Result<()> {
    let sent = code.connect(Event::StopAsked)?;
    let stop = sent
        .first()
        .context("the connection sent the wrapper no stop")?;
    if Halt::sent(stop).is_some() {
        code.connect(Event::Paused(PauseReport::default()))?;
    }
    code.wrapper = Wrapper::StopsCommand;
    Ok(())
}

fn stop_crosses_exit(code: &mut Code, _: &Picks) -> Result<()> {
    code.connect(Event::StopAsked)?;
    Ok(())
}

fn pauses(code: &mut Code, _: &Picks) -> Result<()> {
    let paused = matches!(
        code.connection_phase(),
        Some(Phase::Saving | Phase::Paused | Phase::Waiting(_))
    );
    if paused || code.wrapper == Wrapper::StopsCommand {
        return Ok(());
    }
    ensure!(
        matches!(code.connection_phase(), Some(Phase::Running { .. })),
        "the wrapper runs no agent to pause"
    );
    code.restart = Some(RestartState::Begun);
    let sent = code.connect(Event::StopAsked)?;
    let stop = sent
        .first()
        .context("the connection sent the wrapper no stop")?;
    ensure!(
        Halt::sent(stop).is_some(),
        "the restart's stop saves nothing: {stop:?}"
    );
    code.connect(Event::Paused(PauseReport::default()))?;
    Ok(())
}

fn resumes(code: &mut Code, _: &Picks) -> Result<()> {
    let event = match code.connection_phase() {
        Some(Phase::Waiting(Wait::Restart(RestartStep::Proving))) => {
            Event::Proven(Ok(Pause::Paused))
        }
        Some(Phase::Running { prior: Some(_) }) => Event::Started(child(true)),
        phase => bail!("the wrapper waits for no restore at {phase:?}"),
    };
    code.connect(event)?;
    Ok(())
}

fn command_exits(code: &mut Code, _: &Picks) -> Result<()> {
    code.wrapper = Wrapper::Reported;
    Ok(())
}

fn report_exit(code: &mut Code, _: &Picks) -> Result<()> {
    code.connect(finished())?;
    code.complete_step(ExecutionState::Finished)
}

fn stop_survivors(code: &mut Code, _: &Picks) -> Result<()> {
    let (connection, reported) = code.reported()?;
    let preparation = exit::preparation(&EXECUTION, &connection.ending, reported);
    ensure!(preparation.stop_survivors, "the end stops no survivors");
    code.complete_step(ExecutionState::StoppingSurvivors)
}

fn verify(code: &mut Code, _: &Picks) -> Result<()> {
    code.reported()?;
    code.complete_step(ExecutionState::Verifying)
}

fn complete(code: &mut Code, _: &Picks) -> Result<()> {
    let (connection, reported) = code.reported()?;
    let records = ExitRecords {
        records: code.records(),
        space_done: false,
        takes_restore: true,
    };
    let decided = exit::exit(&EXECUTION, &connection.ending, reported, true, &records);
    let end = decided.end.context("the end records no end of the agent")?;
    ensure!(
        decided.acknowledge == Some(true),
        "the wrapper is not acknowledged"
    );
    code.ended = Some(end.kind);
    code.recorded = None;
    code.stop = None;
    code.wrapper = Wrapper::Ended;
    Ok(())
}

fn daemon_restarts(code: &mut Code, _: &Picks) -> Result<()> {
    let recorded = code.recorded.context("the execution is forgotten")?;
    ensure!(recorded.connected(), "{recorded} is not connected");
    code.recorded = Some(ExecutionState::Unknown);
    code.connection = None;
    code.reported = None;
    code.unrecorded = false;
    Ok(())
}

fn reattach(code: &mut Code, _: &Picks) -> Result<()> {
    let stop = code.reattach()?;
    code.connection = Some(Connection::reattached(stop, true, false));
    Ok(())
}

fn reattach_paused(code: &mut Code, _: &Picks) -> Result<()> {
    code.saved = SavedStop::Paused;
    code.restart.get_or_insert(RestartState::Begun);
    let stop = code.reattach()?;
    code.connection = Some(Connection::reattached(stop, true, true));
    code.connect(Event::ReattachedWaiting(EarlierPause::Recorded))?;
    Ok(())
}

fn wrapper_lost(code: &mut Code, _: &Picks) -> Result<()> {
    ensure!(
        code.recorded == Some(ExecutionState::Unknown),
        "only an unknown execution is lost"
    );
    code.recorded = None;
    code.stop = None;
    code.wrapper = Wrapper::Ended;
    Ok(())
}

fn end_unrecorded(code: &mut Code, _: &Picks) -> Result<()> {
    ensure!(code.wrapper == Wrapper::Reported, "the command runs");
    if code.reported.is_none() {
        code.connect(finished())?;
    }
    let recorded = code.recorded.context("the execution is forgotten")?;
    ensure!(recorded.connected(), "{recorded} is not connected");
    code.connection = None;
    code.reported = None;
    code.unrecorded = true;
    Ok(())
}

fn mark_unrecorded(code: &mut Code, _: &Picks) -> Result<()> {
    ensure!(code.unrecorded, "no end went unrecorded");
    let recorded = code.recorded.context("the execution is forgotten")?;
    ensure!(recorded.connected(), "{recorded} is not connected");
    code.recorded = Some(ExecutionState::Unknown);
    code.unrecorded = false;
    Ok(())
}

mod tests;
