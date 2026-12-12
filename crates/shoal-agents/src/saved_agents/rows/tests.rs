use anyhow::Result;
use shoal_daemon_base::claims::DaemonRun;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::agent_ends::EndCause;
use shoal_protocol::executions::{Record, TrackedAgent};
use shoal_protocol::state::AgentState;
use shoal_protocol::time::UnixTime;
use shoal_store::test_support::{migrated_with, seeds, write, write_with};

use super::*;
use crate::execution::recovery::{RecordExt as _, SavedKind};
use crate::follow_ups::FollowUps;
use shoal_protocol::config::permissions::{PermissionChange, PermissionsConfig};

fn at(seconds: i64) -> UnixTime {
    UnixTime::from_seconds(seconds)
}

fn record(stage: Stage, cause: Option<EndCause>) -> Record {
    Record::new(&TrackedAgent::named("claude"), cause.as_ref(), stage, None)
}

/// The cause memory pressure saves.
fn memory() -> EndCause {
    EndCause::Pressure {
        load: shoal_protocol::agent_ends::Load::Memory,
        reading: None,
    }
}

fn kinds(entries: &[SavedEntry]) -> Vec<(&str, SavedKind)> {
    (entries.iter())
        .map(|entry| (entry.execution.as_str(), entry.kind()))
        .collect()
}

fn stopped(entry: &SavedEntry) -> &Record {
    match &entry.value {
        SavedValue::Stopped(record) => record,
        value => panic!("a stopped agent, not {value:?}"),
    }
}

#[test]
fn a_space_lists_its_stopped_agents_then_last_sessions_then_commands() -> Result<()> {
    let mut db = migrated_with(crate::migrations::TESTED)?;
    let tx = write(&mut db)?;
    let space = SpaceId::from("space");
    seeds::bare_space(&tx, &space)?;
    let key = |execution: &'static str| (&space, ExecutionId::from(execution));
    let (s, e) = key("command");
    let _ = save_command(&tx, (s, &e), vec!["make".into()], at(1))?;
    let (s, e) = key("b");
    let _ = save_agent(&tx, (s, &e), record(Stage::Stopped, None), None, at(2))?;
    let last = record(Stage::Stopped, None).into_last_session("a".into(), None);
    let _ = save_last_session(&tx, &space, last, at(3))?;
    let (s, e) = key("c");
    let _ = save_agent(&tx, (s, &e), record(Stage::Stopping, None), None, at(4))?;

    let listed = of_space(&tx.state(), &space);
    assert_eq!(
        kinds(&listed),
        [
            ("b", SavedKind::Stopped),
            ("c", SavedKind::Stopped),
            ("a", SavedKind::LastSession),
            ("command", SavedKind::Command),
        ]
    );
    assert_eq!(by_space(&tx.state()).get(&space), Some(&listed));
    Ok(())
}

#[test]
fn a_later_save_keeps_what_the_first_named_and_the_stage_it_reached() -> Result<()> {
    let mut db = migrated_with(crate::migrations::TESTED)?;
    let tx = write(&mut db)?;
    let space = SpaceId::from("space");
    seeds::bare_space(&tx, &space)?;
    let execution = ExecutionId::from("execution");
    let key = (&space, &execution);
    let first = Record {
        turn: Some(AgentState::Idle),
        for_load: true,
        ..record(Stage::Stopping, Some(memory()))
    };
    let _ = save_agent(&tx, key, first, None, at(1))?;
    let _ = save_agent(&tx, key, record(Stage::Stopped, None), None, at(2))?;
    let _ = save_agent(&tx, key, record(Stage::Stopping, None), None, at(3))?;

    let (_, entry) = of_execution(&tx.state(), &execution).unwrap();
    let saved = stopped(&entry);
    assert_eq!(saved.stage, Some(Stage::Stopped));
    assert_eq!(saved.cause, Some(memory()));
    assert_eq!(saved.turn, Some(AgentState::Idle));
    assert!(saved.for_load);
    assert_eq!(entry.saved_at, at(3));
    Ok(())
}

#[test]
fn what_restores_an_agent_follows_the_last_save_that_names_it() -> Result<()> {
    let mut db = migrated_with(crate::migrations::TESTED)?;
    let tx = write(&mut db)?;
    let space = SpaceId::from("space");
    seeds::bare_space(&tx, &space)?;
    let execution = ExecutionId::from("execution");
    let key = (&space, &execution);
    let environment = BTreeMap::from([("HERDR_ENV".to_owned(), "1".to_owned())]);
    let queue = Some(Restore::Queue(environment.clone()));
    let _ = save_agent(&tx, key, record(Stage::Stopped, None), queue, at(1))?;
    assert_eq!(
        restore_requests(&tx.state(), &space),
        [(execution.clone(), environment)]
    );

    // A save that names no restorer keeps the one before.
    let _ = save_agent(&tx, key, record(Stage::Stopped, None), None, at(2))?;
    assert_eq!(restore_requests(&tx.state(), &space).len(), 1);

    let _ = clear_restore_request(&tx, &execution)?;
    assert!(restore_requests(&tx.state(), &space).is_empty());
    let (_, entry) = of_execution(&tx.state(), &execution).unwrap();
    assert_eq!(entry.restorer, Restorer::User);
    Ok(())
}

#[test]
fn a_stopped_agent_kept_as_a_last_session_keeps_its_stop() -> Result<()> {
    let mut db = migrated_with(crate::migrations::TESTED)?;
    let tx = write(&mut db)?;
    let space = SpaceId::from("space");
    seeds::bare_space(&tx, &space)?;
    let execution = ExecutionId::from("execution");
    let saved = record(Stage::Stopped, Some(EndCause::UserStop));
    let _ = save_agent(&tx, (&space, &execution), saved, None, at(7))?;

    let (kept, _) = keep_as_last_session(&tx, &execution)?;

    assert!(kept);
    let (_, entry) = of_execution(&tx.state(), &execution).unwrap();
    let SavedValue::LastSession(last) = entry.value else {
        panic!("a last session: {entry:?}");
    };
    let stop = last.stop.unwrap();
    assert_eq!(stop.cause, Some(EndCause::UserStop));
    assert_eq!(stop.at, Some(at(7)));
    Ok(())
}

#[test]
fn only_a_stop_that_never_reached_its_agent_is_undelivered() -> Result<()> {
    let mut db = migrated_with(crate::migrations::TESTED)?;
    let tx = write(&mut db)?;
    let space = SpaceId::from("space");
    seeds::bare_space(&tx, &space)?;
    let (stopping, stopped) = (ExecutionId::from("stopping"), ExecutionId::from("stopped"));
    let _ = save_agent(
        &tx,
        (&space, &stopping),
        record(Stage::Stopping, None),
        None,
        at(1),
    )?;
    let _ = save_agent(
        &tx,
        (&space, &stopped),
        record(Stage::Stopped, None),
        None,
        at(1),
    )?;

    assert!(discard_undelivered(&tx, &stopping)?.0);
    assert!(!discard_undelivered(&tx, &stopped)?.0);
    assert_eq!(
        kinds(&of_space(&tx.state(), &space)),
        [("stopped", SavedKind::Stopped)]
    );
    Ok(())
}

#[test]
fn a_pause_the_daemon_never_heard_moves_only_a_stopping_record() -> Result<()> {
    let mut db = migrated_with(crate::migrations::TESTED)?;
    let tx = write(&mut db)?;
    let space = SpaceId::from("space");
    seeds::bare_space(&tx, &space)?;
    let (stopping, last) = (ExecutionId::from("stopping"), ExecutionId::from("last"));
    let _ = save_agent(
        &tx,
        (&space, &stopping),
        record(Stage::Stopping, None),
        None,
        at(1),
    )?;
    let session = record(Stage::Stopped, None).into_last_session(last.clone(), None);
    let _ = save_last_session(&tx, &space, session, at(1))?;

    assert!(paused_unheard(&tx, &stopping)?.0);
    assert!(!paused_unheard(&tx, &last)?.0);
    let (_, entry) = of_execution(&tx.state(), &stopping).expect("the record stays");
    assert_eq!(stopped(&entry).stage, Some(Stage::Stopped));
    assert_eq!(
        kinds(&of_space(&tx.state(), &space)),
        [
            ("stopping", SavedKind::Stopped),
            ("last", SavedKind::LastSession)
        ]
    );
    Ok(())
}

#[test]
fn a_claimed_agent_refuses_another_claim_and_changes_until_released() -> Result<()> {
    let mut db = migrated_with(crate::migrations::TESTED)?;
    let tx = write_with(&mut db, crate::migrations::TESTED)?;
    let space = SpaceId::from("space");
    seeds::bare_space(&tx, &space)?;
    let execution = ExecutionId::from("execution");
    let _ = save_agent(
        &tx,
        (&space, &execution),
        record(Stage::Stopped, None),
        None,
        at(1),
    )?;
    let run = DaemonRun::new();

    assert!(claim(&tx, &run, &execution)?.claimed);
    assert!(claim(&tx, &run, &execution).is_err());
    let change = shoal_protocol::config::permissions::PermissionChange::default();
    assert!(change_permission(&tx, &execution, &change).is_err());
    assert!(!keep_as_last_session(&tx, &execution)?.0);

    // Releasing the claim clears it from the record as its write commits.
    let held = claim_of(&tx.state(), &execution).expect("the claim the restore took");
    let _ = shoal_daemon_base::claims::records::release(&tx, held);
    tx.commit()?;
    let tx = write_with(&mut db, crate::migrations::TESTED)?;
    assert!(claim(&tx, &run, &execution).is_ok());
    Ok(())
}

#[test]
fn forgetting_a_claimed_agent_releases_its_claim() -> Result<()> {
    let mut db = migrated_with(crate::migrations::TESTED)?;
    let tx = write(&mut db)?;
    let space = SpaceId::from("space");
    seeds::bare_space(&tx, &space)?;
    let execution = ExecutionId::from("execution");
    let _ = save_agent(
        &tx,
        (&space, &execution),
        record(Stage::Stopped, None),
        None,
        at(1),
    )?;
    let _ = claim(&tx, &DaemonRun::new(), &execution)?;

    let _ = forget(&tx, &space, std::slice::from_ref(&execution))?;

    assert!(of_space(&tx.state(), &space).is_empty());
    let state = tx.state();
    let mut claims = state.all::<shoal_store::claims::ClaimsKind>();
    assert!(claims.next().is_none());
    Ok(())
}

#[test]
fn a_request_naming_one_space_leaves_what_another_saved() -> Result<()> {
    let mut db = migrated_with(crate::migrations::TESTED)?;
    let tx = write(&mut db)?;
    let (space, other) = (SpaceId::from("space"), SpaceId::from("other"));
    seeds::bare_space(&tx, &space)?;
    seeds::bare_space(&tx, &other)?;
    let theirs = ExecutionId::from("theirs");
    let _ = save_agent(
        &tx,
        (&other, &theirs),
        record(Stage::Stopped, None),
        None,
        at(1),
    )?;
    let _ = claim(&tx, &DaemonRun::new(), &theirs)?;
    let named = std::slice::from_ref(&theirs);

    assert_eq!(claims_in(&tx.state(), &space, named), []);
    assert!(of_execution_in(&tx.state(), &space, &theirs).is_none());
    let _ = forget(&tx, &space, named)?;

    let kept = of_space(&tx.state(), &other);
    assert_eq!(kinds(&kept), [("theirs", SavedKind::Stopped)]);
    assert!(kept[0].claimed);
    Ok(())
}

#[test]
fn a_removed_space_takes_what_it_saved_with_it() -> Result<()> {
    let mut db = migrated_with(crate::migrations::TESTED)?;
    let tx = write_with(&mut db, crate::migrations::TESTED)?;
    let space = SpaceId::from("space");
    seeds::bare_space(&tx, &space)?;
    let execution = ExecutionId::from("a");
    let _ = save_agent(
        &tx,
        (&space, &execution),
        record(Stage::Stopped, None),
        None,
        at(1),
    )?;

    shoal_store::test_support::seeds::forget_space(&tx, &space)?;
    tx.commit()?;

    let tx = write_with(&mut db, crate::migrations::TESTED)?;
    assert!(by_space(&tx.state()).is_empty());
    Ok(())
}

#[test]
fn a_space_the_store_lacks_saves_nothing() -> Result<()> {
    let mut db = migrated_with(crate::migrations::TESTED)?;
    let tx = write(&mut db)?;
    let (space, execution) = (SpaceId::from("gone"), ExecutionId::from("a"));

    let follow_ups = save_agent(
        &tx,
        (&space, &execution),
        record(Stage::Stopped, None),
        None,
        at(1),
    )?;

    assert_eq!(follow_ups, FollowUps::default());
    assert!(by_space(&tx.state()).is_empty());
    Ok(())
}

#[test]
fn an_execution_that_goes_releases_the_claim_its_restore_held() -> Result<()> {
    let mut db = migrated_with(crate::migrations::TESTED)?;
    let tx = write(&mut db)?;
    let space = SpaceId::from("space");
    seeds::bare_space(&tx, &space)?;
    let execution = ExecutionId::from("execution");
    let _ = save_agent(
        &tx,
        (&space, &execution),
        record(Stage::Stopped, None),
        None,
        at(1),
    )?;
    let _ = claim(&tx, &DaemonRun::new(), &execution)?;

    let _ = release_with_execution(&tx, &execution)?;

    // The saved agent stays for `shoal resume`, unclaimed at once, so the
    // rest of the write may claim it again.
    let kept = of_space(&tx.state(), &space);
    assert_eq!(kinds(&kept), [("execution", SavedKind::Stopped)]);
    assert!(!kept[0].claimed);
    assert!(claim(&tx, &DaemonRun::new(), &execution)?.claimed);
    Ok(())
}

#[test]
fn a_start_takes_only_what_a_restore_holds() -> Result<()> {
    let mut db = migrated_with(crate::migrations::TESTED)?;
    let tx = write(&mut db)?;
    let space = SpaceId::from("space");
    seeds::bare_space(&tx, &space)?;
    let (claimed, unclaimed) = (ExecutionId::from("claimed"), ExecutionId::from("unclaimed"));
    for execution in [&claimed, &unclaimed] {
        let _ = save_agent(
            &tx,
            (&space, execution),
            record(Stage::Stopped, None),
            None,
            at(1),
        )?;
    }
    let _ = claim(&tx, &DaemonRun::new(), &claimed)?;

    let named = [claimed.clone(), unclaimed.clone()];
    let held = restored_by_start(&tx.state(), &space, &named, (None, false))?;
    assert_eq!(held, std::slice::from_ref(&claimed));
    // A start whose caller may restore the space takes what no claim holds,
    // as once a daemon restart released its resume's claim, while its
    // permissions are the ones the start runs with.
    let same = PermissionsConfig::default();
    assert_eq!(
        restored_by_start(&tx.state(), &space, &named, (Some(&same), true))?,
        [claimed, unclaimed.clone()]
    );
    let change = PermissionChange::assigned("push=direct")?;
    let _ = change_permission(&tx, &unclaimed, &change)?;
    assert!(restored_by_start(&tx.state(), &space, &named, (Some(&same), true)).is_err());
    // A claimed one is checked too, as another resume may have claimed it
    // after the change.
    let claimed_again = [unclaimed.clone()];
    let _ = claim(&tx, &DaemonRun::new(), &unclaimed)?;
    assert!(restored_by_start(&tx.state(), &space, &claimed_again, (Some(&same), false)).is_err());
    Ok(())
}

#[test]
fn a_claim_its_space_s_removal_left_gives_way_to_the_next() -> Result<()> {
    let mut db = migrated_with(crate::migrations::TESTED)?;
    let tx = write_with(&mut db, crate::migrations::TESTED)?;
    let space = SpaceId::from("space");
    seeds::bare_space(&tx, &space)?;
    let execution = ExecutionId::from("execution");
    let save = |tx: &shoal_store::Write<'_>| {
        save_agent(
            tx,
            (&space, &execution),
            record(Stage::Stopped, None),
            None,
            at(1),
        )
    };
    let _ = save(&tx)?;
    let _ = claim(&tx, &DaemonRun::new(), &execution)?;
    // The space goes with its records, then a restore of it saves the agent
    // again under its execution.
    shoal_store::test_support::seeds::forget_space(&tx, &space)?;
    tx.commit()?;
    let tx = write_with(&mut db, crate::migrations::TESTED)?;
    seeds::bare_space(&tx, &space)?;
    let _ = save(&tx)?;

    assert!(claim(&tx, &DaemonRun::new(), &execution)?.claimed);
    Ok(())
}

/// What executions saved, as their records keep them: each kind of detail
/// at the stage and restorer its migration sample's row gives it, and one
/// a claim restores while its stop has yet to reach the agent.
pub(crate) fn samples() -> Vec<StoredSaved> {
    let details = crate::saved_agents::stored::tests::samples();
    let mut samples: Vec<StoredSaved> = (details.into_iter().enumerate())
        .map(|(at, details)| {
            let (stage, restorer) = match at {
                0 => (SavedStage::Stopped, Restorer::Queue),
                1 => (SavedStage::LastSession, Restorer::User),
                2 | 3 => (SavedStage::Stopped, Restorer::Wrapper),
                4 => (SavedStage::Command, Restorer::User),
                _ => (SavedStage::Stopped, Restorer::User),
            };
            let saved = (&SpaceId::from("space"), &format!("saved-{at}").into());
            StoredSaved::new(saved, stage, restorer, details)
        })
        .collect();
    let claimed = StoredSaved {
        execution_id: format!("saved-{}", samples.len()).into(),
        stage: SavedStage::Stopping,
        claim: Some(ClaimId::for_test(7)),
        restorer: Restorer::User,
        ..samples[0].clone()
    };
    samples.push(claimed);
    samples
}
