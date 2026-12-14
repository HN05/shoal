//! Starts another joined machine sends here, at once or through a claim of
//! the hub's pool, which keep what made them.
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_protocol::hub::routing::{Forwarded, Vouched};
use shoal_protocol::launches::{Carried, Launch, LaunchSource, PooledSpace, StartTarget};
use shoal_protocol::protocol::{Body, LaunchMethod, Launched, Method, Operation, Response};

use crate::daemon::test_daemon::TestDaemon;
use crate::daemon::test_support::global_config;

fn nightly() -> LaunchSource {
    LaunchSource::Trigger {
        name: "nightly".into(),
        firing: "nightly-firing".into(),
    }
}

/// A daemon whose agent `claude` starts without limits, on a paused clock.
///
/// A start another machine sent waits for the hub to list its space before
/// it answers, and this daemon reports to no hub, so the wait runs out at
/// once instead of in real time.
async fn daemon() -> TestDaemon {
    let daemon = TestDaemon::start().await;
    daemon.manager.publish_config(global_config(
        "[machine]\nmax_heavy_agents = 1000\n[machine.overload.disk]\nenabled = false\n\
         [agents.profiles.claude]\ncommand = ['sh']\n",
    ));
    tokio::time::pause();
    daemon
}

/// A chat in this daemon's repository that the trigger `nightly` made on
/// another machine, as that machine sends it here.
fn triggered_chat(daemon: &TestDaemon) -> Launch {
    Launch {
        target: Some(StartTarget::Repository(daemon.repository.id.to_string())),
        mode: Some("chat".into()),
        agent: Some("claude".into()),
        forwarded: Some(Carried {
            source: Some(nightly()),
            ..Carried::default()
        }),
        ..Launch::default()
    }
}

/// What this daemon launched for `launch`, which another machine forwarded
/// as the user's start, for the space `space` where the start names one.
async fn launched_from_elsewhere(
    daemon: &TestDaemon,
    launch: Launch,
    space: Option<SpaceId>,
) -> Launched {
    let launch = Box::new(launch);
    let method = Method::Operation(Operation::Launch(LaunchMethod::Launch { launch }));
    let request = Forwarded {
        caller: Vouched::User,
        method: serde_json::to_value(method).unwrap(),
        summary: "start".into(),
        space,
        unheard: false,
    };
    let answered = daemon
        .manager
        .hub
        .serve_forwarded(&*daemon.manager, request);
    let bodies: Vec<Body> = (answered.await.unwrap().frames.into_iter())
        .map(|frame| serde_json::from_value::<Response>(frame).unwrap().body)
        .collect();
    let answer = format!("{bodies:?}");
    let launched = bodies.into_iter().find_map(|body| match body {
        Body::Launched(launched) => Some(launched),
        _ => None,
    });
    launched.unwrap_or_else(|| panic!("the start launched, not {answer}"))
}

/// The source the agent of `launched` starts with, which its queue entry
/// carries, and whether its start engaged the user.
async fn started_by(daemon: &TestDaemon, launched: &Launched) -> (Option<LaunchSource>, bool) {
    let manager = &daemon.manager;
    let space = &launched.space.id;
    let entry = launched.entry.as_ref().expect("the agent's queue entry");
    let source = manager.agents.consume_queue_entry(&entry.id, space).await;
    let engaged = manager.agents.interactions();
    (source, engaged.contains_key(space))
}

#[tokio::test]
async fn a_trigger_s_start_another_machine_sends_here_keeps_its_source() {
    let daemon = daemon().await;

    let launched = launched_from_elsewhere(&daemon, triggered_chat(&daemon), None).await;

    let (source, engaged) = started_by(&daemon, &launched).await;
    assert_eq!(source, Some(nightly()));
    assert!(
        !engaged,
        "a trigger's start is no interaction of the user's"
    );
}

#[tokio::test]
async fn a_trigger_s_start_this_machine_claims_from_the_pool_keeps_its_source() {
    let daemon = daemon().await;
    let space = SpaceId::generate();
    let launch = Launch {
        pooled: Some(PooledSpace {
            edits: Box::default(),
            id: space.clone(),
            number: SpaceNumber::new(7),
        }),
        ..triggered_chat(&daemon)
    };

    let launched = launched_from_elsewhere(&daemon, launch, Some(space.clone())).await;

    assert_eq!(launched.space.id, space);
    let (source, engaged) = started_by(&daemon, &launched).await;
    assert_eq!(source, Some(nightly()));
    assert!(
        !engaged,
        "a trigger's start is no interaction of the user's"
    );
}

#[tokio::test]
async fn a_start_this_machine_won_from_the_pool_starts_in_the_slot_its_claim_held() {
    let daemon = daemon().await;
    // The claim took the machine's last slot as it bid, so nothing is left
    // for the start but that slot.
    daemon.manager.publish_config(global_config(
        "[machine]\nmax_heavy_agents = 0\n[machine.overload.disk]\nenabled = false\n\
         [agents.profiles.claude]\ncommand = ['sh']\n[modes.chat]\nweight = 'heavy'\n",
    ));
    let space = SpaceId::generate();
    let launch = Launch {
        pooled: Some(PooledSpace {
            edits: Box::default(),
            id: space.clone(),
            number: SpaceNumber::new(7),
        }),
        ..triggered_chat(&daemon)
    };

    let launched = launched_from_elsewhere(&daemon, launch, Some(space)).await;

    let entry = launched.entry.expect("the agent's queue entry");
    assert_eq!(entry.state, shoal_protocol::state::QueueState::Starting);
}

#[tokio::test]
async fn a_claimed_chat_waits_on_the_edited_blocker_and_keeps_its_reason() {
    let daemon = daemon().await;
    let space = SpaceId::generate();
    let pr = "https://forge.example/team/app/pulls/17";
    let mut pooled = PooledSpace {
        edits: Box::default(),
        id: space.clone(),
        number: SpaceNumber::new(7),
    };
    pooled.edits.revision = 1;
    pooled
        .edits
        .reasons
        .insert(pr.into(), "Waiting for the API".into());
    let launch = Launch {
        pooled: Some(pooled),
        blockers: vec![pr.into()],
        ..triggered_chat(&daemon)
    };

    let launched = launched_from_elsewhere(&daemon, launch, Some(space.clone())).await;
    assert_eq!(
        launched.entry.unwrap().state,
        shoal_protocol::state::QueueState::Queued
    );
    let selector = shoal_protocol::space_names::SpaceSelector::id(&space);
    let progress = daemon
        .manager
        .spaces
        .space_progress(&selector)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(progress.blockers.len(), 1, "{progress:?}");
    assert_eq!(progress.blockers[0].target, pr);
    assert_eq!(progress.blockers[0].reason, "Waiting for the API");
    assert_inherited_progress(&daemon, &space, &progress).await;
}

async fn assert_inherited_progress(
    daemon: &TestDaemon,
    space: &SpaceId,
    expected: &shoal_protocol::progress::Progress,
) {
    use crate::daemon::events::EventItem;
    use shoal_protocol::events::SpaceEvent::{BlockerAdded, ProgressChanged};

    let events = daemon.manager.space_events(None, 100).await.unwrap();
    let changes: Vec<_> = events
        .iter()
        .filter_map(|item| match item {
            EventItem::Event(event) if &event.details.space_id == space => {
                Some(&event.details.event)
            }
            _ => None,
        })
        .filter(|event| matches!(event, BlockerAdded { .. } | ProgressChanged { .. }))
        .collect();
    let [BlockerAdded { blocker }, ProgressChanged { progress }] = changes.as_slice() else {
        panic!("expected the inherited blocker and progress, got {changes:?}")
    };
    assert_eq!(blocker.blocker, expected.blockers[0]);
    assert_eq!(progress.as_ref(), expected);
}
