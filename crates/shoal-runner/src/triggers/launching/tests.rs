//! Runs a restart left launching, which the next pass settles once.
use std::time::Duration;

use serde_json::json;
use shoal_forge_types::items::reference::ItemRef;
use shoal_protocol::launches::LaunchSource;
use shoal_protocol::triggers::{RunOrigin, RunOutcome, TriggerRun};

use super::*;
use crate::stand_in::Fixture;
use crate::triggers::tests::{outcomes, pass, runs};

const HOURLY: &str = "[triggers.check]\non = 'timer'\nevery = '1h'\nmode = 'chat'\n\
                      agent = 'claude'\ntask = 'Check'\n";

const PR: &str = "https://forge.example/team/repo/pulls/7";

/// The trigger `check`, which fired just now, so a pass fires it no more.
async fn fixture() -> Fixture {
    let fixture = Fixture::new(HOURLY).await;
    let (scope, now) = (fixture.repository().to_string(), UnixTime::now());
    (fixture.runner.store)
        .write(move |tx| {
            state::state(tx, &scope, "check", now);
            state::fired(tx, &scope, "check", now);
            Ok(())
        })
        .await
        .unwrap();
    fixture
}

/// A launch of the trigger `check` as the firing `firing`.
fn firing_launch(firing: &str) -> FiringLaunch {
    let launch = json!({"mode": "chat", "agent": "claude"});
    FiringLaunch {
        firing: firing.into(),
        waiting: Waiting {
            launch: serde_json::from_value(launch).unwrap(),
            key: None,
        },
    }
}

/// Record a run of `check` that launches, for the PR `item` whose request
/// it took, with `launch` once it recorded one, as a crash leaves it.
async fn launching_run(fixture: &Fixture, item: Option<&str>, launch: Option<FiringLaunch>) {
    let scope = fixture.repository().to_string();
    let item: Option<ItemRef> = item.map(|item| item.parse().unwrap());
    let at = UnixTime::now() - Duration::from_secs(60);
    (fixture.runner.store)
        .write(move |tx| {
            let run = TriggerRun {
                at,
                origin: RunOrigin::Source,
                outcome: RunOutcome::Launching,
                reason: None,
                space_id: None,
                queue_entry: None,
                item: item.clone(),
            };
            if let Some(url) = &item {
                state::consumptions::take(tx, &scope, "check", url, at);
            }
            let id = state::record(tx, &scope, "check", &run, None);
            if let Some(launch) = &launch {
                state::begin_launch(tx, id, launch);
            }
            Ok(())
        })
        .await
        .unwrap();
}

/// Send `launch` as the trigger's daemon would have before a crash: the
/// space it opened.
async fn sent(fixture: &Fixture, launch: FiringLaunch) -> SpaceId {
    let source = LaunchSource::Trigger {
        name: "check".to_owned(),
        firing: launch.firing,
    };
    let launches = fixture.daemon().launches();
    launches
        .launch(launch.waiting.launch, source)
        .await
        .unwrap()
}

fn taken(fixture: &Fixture) -> Vec<ItemRef> {
    let scope = fixture.repository().to_string();
    let taken = state::consumptions::taken(&fixture.runner.store.state(), &scope, "check");
    taken.into_iter().collect()
}

#[tokio::test]
async fn a_launch_that_went_out_starts_its_run_without_another() {
    let fixture = fixture().await;
    launching_run(&fixture, Some(PR), Some(firing_launch("f1"))).await;
    let space = sent(&fixture, firing_launch("f1")).await;

    pass(&fixture, UnixTime::now()).await;

    let runs = runs(&fixture, "check").await;
    assert_eq!(outcomes(&runs), [RunOutcome::Started]);
    assert_eq!(runs[0].space_id, Some(space.clone()));
    assert_eq!(fixture.recorded.opened_spaces(), [space]);
    assert_eq!(taken(&fixture), [PR.parse().unwrap()]);
}

#[tokio::test]
async fn a_recorded_launch_that_never_went_out_goes_out_once() {
    let fixture = fixture().await;
    launching_run(&fixture, None, Some(firing_launch("f1"))).await;

    pass(&fixture, UnixTime::now()).await;
    pass(&fixture, UnixTime::now()).await;

    let runs = runs(&fixture, "check").await;
    assert_eq!(outcomes(&runs), [RunOutcome::Started]);
    let opened = fixture.recorded.opened_spaces();
    assert_eq!(opened.len(), 1);
    let firings = fixture.recorded.firings.lock().unwrap().clone();
    assert_eq!(firings.get("f1"), Some(&opened[0]));
    assert_eq!(runs[0].space_id.as_ref(), Some(&opened[0]));
}

#[tokio::test]
async fn a_run_that_recorded_no_launch_fails_and_gives_its_request_back() {
    let fixture = fixture().await;
    launching_run(&fixture, Some(PR), None).await;

    pass(&fixture, UnixTime::now()).await;

    let runs = runs(&fixture, "check").await;
    assert_eq!(outcomes(&runs), [RunOutcome::Failed]);
    assert!(fixture.recorded.opened_spaces().is_empty());
    assert!(taken(&fixture).is_empty());
}

#[tokio::test]
async fn a_firing_s_launch_names_its_firing_and_its_run_settles() {
    let fixture = fixture().await;
    let run = crate::triggers::tests::fire(&fixture, "check")
        .await
        .unwrap();

    assert_eq!(run.outcome, RunOutcome::Started);
    let firings = fixture.recorded.firings.lock().unwrap().clone();
    let (scope, state) = (
        fixture.repository().to_string(),
        fixture.runner.store.state(),
    );
    assert!(state::launching(&state, &scope, "check").is_empty());
    assert_eq!(
        firings.values().collect::<Vec<_>>(),
        [run.space_id.as_ref().unwrap()]
    );
}

#[tokio::test]
async fn a_firing_settles_the_runs_a_restart_left_before_it_launches() {
    let fixture = fixture().await;
    launching_run(&fixture, Some(PR), None).await;

    let run = crate::triggers::tests::fire(&fixture, "check")
        .await
        .unwrap();

    let runs = runs(&fixture, "check").await;
    assert_eq!(outcomes(&runs), [RunOutcome::Failed, RunOutcome::Started]);
    assert_eq!(runs[1].space_id, run.space_id);
    assert!(taken(&fixture).is_empty());
}
