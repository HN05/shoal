//! Replays the traces of `specs/positions.qnt` against the decisions of a
//! session's usage position. The replay plays the agents that start, report
//! and end the session, and keeps a reading's decision between its start
//! and its commit.
use std::collections::BTreeMap;

use anyhow::{Context, Result};
use shoal_core::test_support::replay::{Action, Picks, Replay};
use shoal_ids::{
    agent_session_ids::AgentSessionId, execution_ids::ExecutionId, space_ids::SpaceId,
};
use shoal_protocol::{agent::Agent, transcripts::ReportedSession};
use shoal_time::UnixTime;

use crate::{
    plan::{self, Cause, Step},
    positions::{Position, Stage},
};

mod spec;

use spec::Spec;

/// When a turn the replay ends ended.
const ENDED: UnixTime = UnixTime::from_seconds(1_000_000);

/// The replay of the spec's traces.
pub fn replay() -> Replay<Code, Spec> {
    Replay::new(Code::default, observe, actions())
}

/// Each of the spec's actions, by name.
pub fn actions() -> [(&'static str, Action<Code>); 7] {
    [
        ("init", init),
        ("start", start),
        ("report", report),
        ("end", end),
        ("beginReading", begin_reading),
        ("commitReading", commit_reading),
        ("restart", restart),
    ]
}

/// The session's position, with the agents and the reading the replay
/// plays.
#[derive(Debug, Default)]
pub struct Code {
    /// The spec's number of the execution that runs the session; 0 for
    /// none.
    runs: i64,
    reported: bool,
    started: i64,
    position: Option<Position>,
    /// The reading under way: the execution it reads for and its step.
    reading: Option<(ExecutionId, Step)>,
}

fn space() -> SpaceId {
    SpaceId::from("space")
}

fn session() -> AgentSessionId {
    AgentSessionId::from("session")
}

fn agent() -> Agent {
    Agent::from("claude")
}

/// The execution the spec numbers `number`.
fn execution(number: i64) -> ExecutionId {
    ExecutionId::from(format!("e{number}"))
}

/// The spec's number of `execution`.
fn number(execution: &ExecutionId) -> i64 {
    let digits = execution.as_str().trim_start_matches('e');
    digits.parse().unwrap_or_default()
}

fn init(code: &mut Code, _: &Picks) -> Result<()> {
    *code = Code::default();
    Ok(())
}

fn start(code: &mut Code, _: &Picks) -> Result<()> {
    code.started += 1;
    code.runs = code.started;
    code.reported = false;
    Ok(())
}

fn report(code: &mut Code, _: &Picks) -> Result<()> {
    let ran = (&agent(), &execution(code.runs));
    let reported = Position::after_report(code.position.clone(), (&space(), &session()), ran);
    code.position = reported.or(code.position.take());
    code.reported = true;
    Ok(())
}

fn end(code: &mut Code, _: &Picks) -> Result<()> {
    if code.reported {
        let ran = (&agent(), &execution(code.runs));
        let previous = code.position.take();
        code.position = Some(Position::after_end(previous, (&space(), &session()), ran));
    }
    code.runs = 0;
    code.reported = false;
    Ok(())
}

fn begin_reading(code: &mut Code, picks: &Picks) -> Result<()> {
    let position = code.position.as_ref().context("no session to read")?;
    let reported = ReportedSession {
        agent: agent(),
        session: session(),
        execution: Some(position.execution.clone()),
        current: code.runs != 0,
        continued_from: None,
    };
    let recorded = code.runs != 0 && execution(code.runs) == position.execution;
    let standing = plan::standing(&reported, Some(position), recorded);
    let cause = match picks.get::<spec::Cause>("cause")? {
        spec::Cause::TurnEnded => Cause::TurnEnded {
            execution: (code.runs != 0).then(|| execution(code.runs)),
            ended: ENDED,
        },
        spec::Cause::Exited => Cause::Exited,
        spec::Cause::Started => Cause::Started,
    };
    let step =
        plan::step(&cause, &reported, standing, true).context("the reading takes nothing")?;
    code.reading = Some((position.execution.clone(), step));
    Ok(())
}

fn commit_reading(code: &mut Code, _: &Picks) -> Result<()> {
    let (execution, step) = code.reading.take().context("no reading under way")?;
    let stage = match step {
        Step::Finish => Stage::Finished,
        Step::Read | Step::Settle { .. } => Stage::Reading,
    };
    let read = Position {
        space: space(),
        session: session(),
        agent: agent(),
        execution,
        stage,
        files: BTreeMap::new(),
    };
    let previous = code.position.as_ref();
    if !Position::superseded(previous, &read) {
        code.position = Some(Position::after_reading(previous, read));
    }
    Ok(())
}

fn restart(code: &mut Code, _: &Picks) -> Result<()> {
    code.reading = None;
    Ok(())
}

fn observe(code: &Code) -> Spec {
    let position = match &code.position {
        Some(position) => spec::Position {
            exists: true,
            execution: number(&position.execution),
            stage: match position.stage {
                Stage::Reading => spec::Stage::Reading,
                Stage::Ended => spec::Stage::Ended,
                Stage::Finished => spec::Stage::Finished,
            },
        },
        None => spec::Position {
            exists: false,
            execution: 0,
            stage: spec::Stage::Reading,
        },
    };
    let reading = match &code.reading {
        Some((execution, step)) => spec::Taking {
            active: true,
            execution: number(execution),
            finishes: *step == Step::Finish,
        },
        None => spec::Taking {
            active: false,
            execution: 0,
            finishes: false,
        },
    };
    Spec {
        runs: code.runs,
        reported: code.reported,
        started: code.started,
        position,
        reading,
    }
}

#[cfg(test)]
mod tests;
