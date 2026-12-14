use std::sync::Mutex;

use shoal_store::test_support::seeds;

use super::*;

/// What the agents recorded for usage, each as a line.
#[derive(Default)]
struct Recorder(Mutex<Vec<String>>);

impl Recorder {
    fn recorded(&self) -> Vec<String> {
        self.0.lock().unwrap().clone()
    }
}

impl UsageRecords for Recorder {
    fn account_reported(
        &self,
        _: &shoal_store::Write<'_>,
        _: &SpaceId,
        _: &ExecutionId,
        _: Option<shoal_protocol::usage::Account>,
    ) {
    }

    fn session_reported(
        &self,
        _: &Write<'_>,
        (space, session): (&SpaceId, &AgentSessionId),
        (agent, execution): (&Agent, &ExecutionId),
    ) {
        let line = format!("reported {space} {session} by {agent} as {execution}");
        self.0.lock().unwrap().push(line);
    }

    fn agent_ended(
        &self,
        _: &Write<'_>,
        (space, session): (&SpaceId, &AgentSessionId),
        (agent, execution): (&Agent, &ExecutionId),
    ) {
        let line = format!("ended {space} {session} by {agent} as {execution}");
        self.0.lock().unwrap().push(line);
    }
}

/// Record the space `space` with the execution `execution`, which runs
/// `agent` where it names one.
fn seeded(tx: &Write<'_>, (space, execution): (&str, &str), agent: Option<&str>) -> Result<()> {
    seeds::bare_space(tx, &SpaceId::from(space))?;
    let mut recorded = shoal_protocol::test_support::execution(execution, space);
    recorded.agent = agent.map(Agent::from);
    seeds::execution(tx, &recorded)
}

fn ids() -> (SpaceId, AgentSessionId, ExecutionId) {
    (
        SpaceId::from("s1"),
        AgentSessionId::from("c1"),
        ExecutionId::from("e1"),
    )
}

#[test]
fn a_report_of_an_agents_session_starts_its_reading() -> Result<()> {
    let mut db = shoal_store::test_support::migrated()?;
    let tx = shoal_store::test_support::write(&mut db)?;
    seeded(&tx, ("s1", "e1"), Some("claude"))?;
    let (space, session, execution) = ids();
    let recorder = Recorder::default();
    record_report(&tx, &recorder, (&space, &session), &execution)?;
    assert_eq!(recorder.recorded(), ["reported s1 c1 by claude as e1"]);
    Ok(())
}

#[test]
fn a_report_of_an_execution_that_runs_no_agent_records_nothing() -> Result<()> {
    let mut db = shoal_store::test_support::migrated()?;
    let tx = shoal_store::test_support::write(&mut db)?;
    seeded(&tx, ("s1", "e1"), None)?;
    let (space, session, execution) = ids();
    let recorder = Recorder::default();
    record_report(&tx, &recorder, (&space, &session), &execution)?;
    assert_eq!(recorder.recorded(), Vec::<String>::new());
    Ok(())
}

#[test]
fn an_end_that_forgot_its_execution_records_the_agents_end() -> Result<()> {
    let mut db = shoal_store::test_support::migrated()?;
    let tx = shoal_store::test_support::write(&mut db)?;
    seeded(&tx, ("s1", "e1"), Some("claude"))?;
    seeds::ended_execution(&tx, &ExecutionId::from("e1"))?;
    let (space, session, execution) = ids();
    let recorder = Recorder::default();
    record_end(
        &tx,
        &recorder,
        (&space, &session),
        (&Agent::from("claude"), &execution),
    )?;
    assert_eq!(recorder.recorded(), ["ended s1 c1 by claude as e1"]);
    Ok(())
}

#[test]
fn an_end_that_keeps_its_execution_unknown_records_nothing() -> Result<()> {
    let mut db = shoal_store::test_support::migrated()?;
    let tx = shoal_store::test_support::write(&mut db)?;
    seeded(&tx, ("s1", "e1"), Some("claude"))?;
    let (space, session, execution) = ids();
    let recorder = Recorder::default();
    record_end(
        &tx,
        &recorder,
        (&space, &session),
        (&Agent::from("claude"), &execution),
    )?;
    assert_eq!(recorder.recorded(), Vec::<String>::new());
    Ok(())
}
