use std::{collections::BTreeMap, path::Path};

use super::{Shared, carried, handed_here, kept_run, uncarried, waits_to_start};
use crate::handed_runs::tests::{RESULT, STARTED, carried_run, handed, running};
use crate::handed_runs::{Delivery, Ended, StoredRun, delivery, get};
use crate::stand_in::Fixture;
use crate::state::WorkspaceState;
use crate::time::UnixTime;

/// What every process of the machine gets, `PATH` here, and what its space
/// sets, a reserved port.
fn shared(path: &str, port: &str) -> Shared {
    Shared {
        machine: BTreeMap::from([("PATH".into(), path.into())]),
        space: BTreeMap::from([("SHOAL_PORT_WEB".into(), port.into())]),
    }
}

fn handing() -> StoredRun {
    StoredRun {
        handed: Some(handed()),
        ..running()
    }
}

fn ended_as(run: StoredRun, delivery: Delivery) -> StoredRun {
    let ended = Some(Ended {
        result: Some(RESULT),
        at: UnixTime::from_seconds(1_797_027_200),
        delivery,
    });
    StoredRun { ended, ..run }
}

#[test]
fn a_package_keeps_a_run_s_directory_in_its_worktree_and_the_callers_own_variables() {
    let shared = shared("/usr/bin", "4100");
    let kept_run = kept_run(&handing(), Path::new("/w"), &shared);
    assert_eq!(kept_run, Some(carried_run()));
}

#[test]
fn a_package_leaves_out_variables_that_name_the_source_machine_or_its_worktree() {
    let mut run = handing();
    let env = &mut run.handed.as_mut().unwrap().env;
    env.insert("PATH".into(), "/w/bin:/opt/homebrew/bin".into());
    env.insert("PWD".into(), "/w/crates/a".into());
    env.insert("SSH_AUTH_SOCK".into(), "/private/agent.sock".into());
    env.insert("CARGO_TARGET_DIR".into(), "/w/target".into());
    let kept_run = kept_run(&run, Path::new("/w"), &shared("/usr/bin", "4100"));
    assert_eq!(kept_run, Some(carried_run()));
}

#[test]
fn a_package_carries_a_run_that_waits_runs_or_ended_by_its_hand_over() {
    let worktree = Path::new("/w");
    let shared = shared("/usr/bin", "4100");
    let kept_of = |run: &StoredRun| kept_run(run, worktree, &shared).is_some();
    assert!(kept_of(&handing()));
    assert!(kept_of(&ended_as(handing(), Delivery::Carried)));
    assert!(!kept_of(&ended_as(handing(), Delivery::Update)));
    assert!(!kept_of(&ended_as(handing(), Delivery::Follower)));
    // A run recorded without its command cannot run elsewhere.
    assert!(!kept_of(&running()));
}

#[test]
fn a_carried_run_takes_this_machine_s_variables_and_its_space_s_over_its_own() {
    let mut own = carried_run();
    own.env.insert("SHOAL_PORT_WEB".into(), "4100".into());
    let here = handed_here(&own, Path::new("/home/u/w"), &shared("/opt/bin", "4200"));
    assert_eq!(here.working_directory, Path::new("/home/u/w/crates/a"));
    let env: Vec<(&str, &str)> = (here.env.iter())
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    assert_eq!(
        env,
        [
            ("PATH", "/opt/bin"),
            ("RUST_LOG", "debug"),
            ("SHOAL_PORT_WEB", "4200")
        ]
    );
}

#[test]
fn a_carried_run_s_end_delivers_nothing_and_a_stay_sends_it_as_an_update() {
    let run = carried(&handing()).unwrap();
    assert_eq!(delivery(&run, true), Delivery::Carried);
    assert!(carried(&run).is_none(), "carried once");
    let ended = ended_as(run, Delivery::Carried);
    let back = uncarried(&ended).unwrap();
    assert!(!back.carried);
    assert_eq!(
        back.ended.map(|ended| ended.delivery),
        Some(Delivery::Update)
    );
    assert!(
        uncarried(&handing()).is_none(),
        "a run no hand-over carried"
    );
}

#[test]
fn a_run_a_package_brought_waits_for_its_runner_and_carries_on_as_it_came() {
    let brought = StoredRun {
        carried_in: Some(carried_run()),
        ..running()
    };
    assert!(waits_to_start(&brought));
    let shared = shared("/opt/bin", "4200");
    assert_eq!(
        kept_run(&brought, Path::new("/x"), &shared),
        Some(carried_run())
    );
    // Once its runner started, it keeps its first arrival.
    let started = StoredRun {
        handed: Some(handed_here(&carried_run(), Path::new("/x"), &shared)),
        started_at: UnixTime::from_seconds(1_797_030_000),
        ..brought
    };
    assert!(!waits_to_start(&started));
    let again = kept_run(&started, Path::new("/x"), &shared).unwrap();
    assert_eq!(again.arrived_at, carried_run().arrived_at);
    assert_eq!(again.env, carried_run().env);
}

#[tokio::test]
async fn a_kept_run_starts_at_its_first_arrival_once_its_worktree_is_ready() {
    let fixture = Fixture::new().await;
    let id = fixture.workspace("w").await.id;
    let (agents, daemon) = (&fixture.agents, &*fixture.daemon);
    fixture
        .set_state(&id, WorkspaceState::Preparing, None)
        .await;
    let kept = agents.keep_carried_runs(daemon, &id, vec![carried_run()]);
    kept.await.unwrap();
    assert!(agents.start_carried_runs(daemon).await.is_empty());

    fixture.set_state(&id, WorkspaceState::Ready, None).await;
    let started: Vec<_> = (agents.start_carried_runs(daemon).await.into_iter())
        .map(|(run, _)| run)
        .collect();
    let starts = fixture.recorded.runner_starts.lock().unwrap().clone();
    assert_eq!(starts, [(started[0].clone(), Some(STARTED))]);
    let run = get(&agents.store.state(), &started[0]).unwrap();
    assert!(run.runner.is_some() && run.handed.is_some());
    assert!(agents.start_carried_runs(daemon).await.is_empty());
}

/// Whether the run a package brought to the workspace of `fixture` ends as
/// failed, with an update, once `fails` makes its start fail.
async fn ends_as_failed(fails: impl FnOnce(&Fixture)) -> bool {
    let fixture = Fixture::new().await;
    let id = fixture.workspace("w").await.id;
    let (agents, daemon) = (&fixture.agents, &*fixture.daemon);
    fails(&fixture);
    let kept = agents.keep_carried_runs(daemon, &id, vec![carried_run()]);
    kept.await.unwrap();

    assert!(agents.start_carried_runs(daemon).await.is_empty());
    let runs = crate::handed_runs::of_space(&agents.store.state(), &id);
    (runs[0].ended).is_some_and(|ended| {
        let code = ended.result.map(|result| result.code);
        (code, ended.delivery) == (Some(1), Delivery::Update)
    })
}

#[tokio::test]
async fn a_carried_run_whose_runner_or_variables_fail_ends_as_failed_with_an_update() {
    use std::sync::atomic::Ordering::SeqCst;
    assert!(ends_as_failed(|fixture| fixture.recorded.fail_runners.store(true, SeqCst)).await);
    let unreadable =
        |fixture: &Fixture| (fixture.recorded.fail_space_environment).store(true, SeqCst);
    assert!(ends_as_failed(unreadable).await);
}
