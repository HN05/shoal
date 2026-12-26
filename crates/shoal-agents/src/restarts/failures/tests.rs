use anyhow::bail;
use shoal_ids::space_ids::SpaceId;

use super::*;
use crate::model::AgentRestart;
use crate::restarts::answers::{Adopted, Waiter};
use crate::restarts::decide::Event;
use crate::restarts::record::{self, Recorded};
use crate::stand_in::Fixture;

const EXECUTION: &str = "restarted";
const REASON: &str = "the store went away";

/// A restart recorded for a space.
#[derive(Clone)]
struct Kept {
    recorded: Recorded,
    generation: OperationId,
}

/// Keep a restart of the agent of a new space for `asked_by`.
async fn keep(fixture: &Fixture, asked_by: Option<&str>) -> Kept {
    let recorded = Recorded {
        space_id: fixture.workspace("agents").await.id,
        execution: EXECUTION.into(),
        restart: AgentRestart::default(),
        asked_by: asked_by.map(SpaceId::from),
        begun: false,
    };
    keep_again(fixture, recorded).await
}

async fn keep_again(fixture: &Fixture, recorded: Recorded) -> Kept {
    let keeping = recorded.clone();
    let (generation, _) = (fixture.agents.store)
        .write(move |tx| record::keep(tx, &keeping))
        .await
        .unwrap();
    Kept {
        recorded,
        generation,
    }
}

/// Have the daemon take `kept` for `waiter`.
async fn take(fixture: &Fixture, kept: &Kept, waiter: Waiter) -> record::Taken {
    request(fixture, &kept.recorded, Some(kept.generation), waiter).await
}

/// Have the daemon take `recorded` for `waiter`: the kept restart of
/// `generation`, or a new one.
async fn request(
    fixture: &Fixture,
    recorded: &Recorded,
    generation: Option<OperationId>,
    waiter: Waiter,
) -> record::Taken {
    let (answers, recorded) = (failures(fixture).answers, recorded.clone());
    (fixture.agents.store)
        .write(move |tx| {
            let waiting = (&answers, waiter, Adopted::default());
            Ok(record::request(tx, &recorded, generation, None, waiting)?.0)
        })
        .await
        .unwrap()
}

/// Keep a restart as [`keep`] does, which the daemon then carries out.
async fn begin(fixture: &Fixture, asked_by: Option<&str>) -> Kept {
    let kept = keep(fixture, asked_by).await;
    let _action = take(fixture, &kept, Waiter::Action(kept.generation)).await;
    kept
}

fn failures(fixture: &Fixture) -> Failures {
    fixture.agents.restarts.failures.clone()
}

/// Fail the restart in one write, running nothing that follows it.
async fn fail(fixture: &Fixture) {
    let failures = failures(fixture);
    let _follow_ups = (fixture.agents.store)
        .write(move |tx| record::fail_execution(tx, &EXECUTION.into(), REASON, &failures))
        .await
        .unwrap();
}

/// Answer those that wait for the restart that it waits for the stopped
/// agent's processes.
async fn wait_for_processes(fixture: &Fixture) {
    let waits = (fixture.agents.store)
        .write(|tx| record::step(tx, &EXECUTION.into(), &Event::Waits("PID 7 survives")))
        .await
        .unwrap();
    (fixture.agents).follow_up(&*fixture.daemon, waits).await;
}

fn told(fixture: &Fixture, space: &str) -> Vec<String> {
    let state = fixture.agents.store.state();
    (shoal_daemon_base::alerts::of_recipient(&state, Some(&space.into())).into_iter())
        .map(|alert| alert.message().to_owned())
        .collect()
}

fn recorded(fixture: &Fixture) -> usize {
    record::all(&fixture.agents.store.state()).unwrap().len()
}

/// The alert that the restart of `kept` failed for [`REASON`].
fn message(fixture: &Fixture, kept: &Kept) -> String {
    let shown = fixture.agents.shown_space(&kept.recorded.space_id);
    format!(
        "The agent of agents did not restart: {REASON}. Run `shoal restart {shown}` if it still runs, or `shoal resume {shown}` if it stopped."
    )
}

fn users(fixture: &Fixture, kept: &Kept) -> [(AlertKind, Option<SpaceId>, String); 1] {
    let space = Some(kept.recorded.space_id.clone());
    [(AlertKind::RecoveryBlocked, space, message(fixture, kept))]
}

#[tokio::test]
async fn the_write_that_fails_a_restart_tells_the_space_that_asked() {
    let fixture = Fixture::new().await;
    let asker = fixture.workspace("asker").await.id;
    let kept = begin(&fixture, Some(asker.as_str())).await;
    fail(&fixture).await;
    assert_eq!(recorded(&fixture), 0);
    assert_eq!(told(&fixture, asker.as_str()), [message(&fixture, &kept)]);
    assert_eq!(fixture.user_alerts(), []);
}

#[tokio::test]
async fn the_user_hears_of_their_own_restart_and_of_one_whose_asker_takes_no_alert() {
    for asked_by in [None, Some("gone")] {
        let fixture = Fixture::new().await;
        let kept = begin(&fixture, asked_by).await;
        fail(&fixture).await;
        assert_eq!(
            fixture.user_alerts(),
            users(&fixture, &kept),
            "{asked_by:?}"
        );
    }
}

#[tokio::test]
async fn a_failure_rolled_back_leaves_the_restart_and_no_alert() {
    let fixture = Fixture::new().await;
    let asker = fixture.workspace("asker").await.id;
    begin(&fixture, Some(asker.as_str())).await;
    let failures = failures(&fixture);
    let rolled_back: Result<()> = (fixture.agents.store)
        .write(move |tx| {
            drop(record::fail_execution(
                tx,
                &EXECUTION.into(),
                REASON,
                &failures,
            )?);
            bail!("a later write failed")
        })
        .await;
    assert!(rolled_back.is_err());
    assert_eq!(recorded(&fixture), 1);
    assert_eq!(told(&fixture, asker.as_str()), Vec::<String>::new());
    assert_eq!(fixture.user_alerts(), []);
}

#[tokio::test]
async fn a_failure_alerts_only_once_no_request_is_left_to_hear_it() {
    for (hears, alerts) in [(true, 0), (false, 1)] {
        let fixture = Fixture::new().await;
        let kept = begin(&fixture, None).await;
        let waiters = failures(&fixture).waiters;
        let Recorded {
            space_id, asked_by, ..
        } = kept.recorded.clone();
        let request = waiters.wait(&space_id, kept.generation, asked_by, Vec::new());
        let _request = hears.then_some(request);
        fail(&fixture).await;
        assert_eq!(recorded(&fixture), 0);
        assert_eq!(
            fixture.user_alerts().len(),
            alerts,
            "a request hears: {hears}"
        );
    }
}

/// A request that began a restart itself hears its failure, unless it has
/// gone or heard that the restart waits for the stopped agent's processes.
#[tokio::test]
async fn a_restart_a_request_began_alerts_once_the_request_no_longer_waits() {
    for (left, alerts) in [("waits", 0), ("gone", 1), ("answered", 1)] {
        let fixture = Fixture::new().await;
        let kept = keep(&fixture, None).await;
        let begun = take(&fixture, &kept, Waiter::Request).await;
        let _begun = (left != "gone").then_some(begun);
        if left == "answered" {
            wait_for_processes(&fixture).await;
        }
        fail(&fixture).await;
        assert_eq!(fixture.user_alerts().len(), alerts, "{left}");
    }
}

/// The requests for a kept restart are about to hear that it waits for
/// processes, once its action takes them.
#[tokio::test]
async fn a_failure_after_the_action_heard_that_the_restart_waits_alerts() {
    let fixture = Fixture::new().await;
    let kept = begin(&fixture, None).await;
    let waiters = failures(&fixture).waiters;
    let id = &kept.recorded.space_id;
    let _request = waiters.wait(id, kept.generation, None, Vec::new());
    wait_for_processes(&fixture).await;
    fail(&fixture).await;
    assert_eq!(fixture.user_alerts(), users(&fixture, &kept));
}

type Ends = fn(&Write<'_>, &Kept, &Failures) -> Result<FollowUps>;

#[tokio::test]
async fn each_write_that_ends_a_restart_without_its_agent_alerts() {
    let ends: [(&str, Ends); 4] = [
        ("stop", |tx, _, failures| {
            record::cancel(tx, &EXECUTION.into(), failures)
        }),
        ("exit", |tx, _, failures| {
            record::execution_ended(tx, &EXECUTION.into(), failures)
        }),
        ("lost wrapper", |tx, _, failures| {
            record::wrapper_lost(tx, &EXECUTION.into(), failures)
        }),
        ("undelivered stop", |tx, kept, failures| {
            record::fail(tx, kept.generation, REASON, failures)
        }),
    ];
    for (end, write) in ends {
        let fixture = Fixture::new().await;
        let kept = begin(&fixture, None).await;
        let failures = failures(&fixture);
        let _follow_ups = (fixture.agents.store)
            .write(move |tx| write(tx, &kept, &failures))
            .await
            .unwrap();
        assert_eq!(recorded(&fixture), 0, "{end}");
        assert_eq!(fixture.user_alerts().len(), 1, "{end}");
    }
}

async fn end_kept(fixture: &Fixture, kept: &Kept, failure: Option<&'static str>) {
    let (generation, failures) = (kept.generation, failures(fixture));
    let _follow_ups = (fixture.agents.store)
        .write(move |tx| record::end_kept(tx, generation, failure, &failures))
        .await
        .unwrap();
}

#[tokio::test]
async fn the_end_of_a_restart_that_never_began_alerts_when_it_failed() {
    for (failure, alerts) in [(Some(REASON), 1), (None, 0)] {
        let fixture = Fixture::new().await;
        let kept = keep(&fixture, None).await;
        end_kept(&fixture, &kept, failure).await;
        assert_eq!(recorded(&fixture), 0);
        assert_eq!(fixture.user_alerts().len(), alerts, "{failure:?}");
    }
}

#[tokio::test]
async fn the_actions_end_does_not_repeat_the_alert_of_the_write_that_failed_it() {
    let fixture = Fixture::new().await;
    let kept = begin(&fixture, None).await;
    fail(&fixture).await;
    end_kept(&fixture, &kept, Some("another reason")).await;
    assert_eq!(fixture.user_alerts(), users(&fixture, &kept));
}

/// A request whose restart's stop never reached the agent goes on waiting
/// while the daemon begins the restart again.
#[tokio::test]
async fn a_request_that_waits_since_an_undelivered_stop_hears_the_failure() {
    for (hears, alerts) in [(true, 0), (false, 1)] {
        let fixture = Fixture::new().await;
        let kept = keep(&fixture, None).await;
        let begun = take(&fixture, &kept, Waiter::Request).await;
        let record::Taken::Begun(attempt, request) = begun else {
            panic!("expected the restart begun");
        };
        let _request = hears.then_some(request);
        let undelivered = (fixture.agents.store)
            .write(move |tx| record::undelivered(tx, attempt))
            .await
            .unwrap();
        (fixture.agents)
            .follow_up(&*fixture.daemon, undelivered)
            .await;
        let _action = take(&fixture, &kept, Waiter::Action(kept.generation)).await;
        fail(&fixture).await;
        let alerted = fixture.user_alerts().len();
        assert_eq!(alerted, alerts, "a request hears: {hears}");
    }
}

/// The daemon's action and its requests are gone once another daemon runs,
/// or once the action answered that the restart waits for processes.
#[tokio::test]
async fn a_restart_the_daemon_carried_out_alerts_without_its_action() {
    let fixture = Fixture::new().await;
    let asker = fixture.workspace("asker").await.id;
    let kept = begin(&fixture, Some(asker.as_str())).await;
    let current = failures(&fixture);
    let next = Failures::new(current.alerts);
    let _follow_ups = (fixture.agents.store)
        .write(move |tx| record::fail_execution(tx, &EXECUTION.into(), REASON, &next))
        .await
        .unwrap();
    assert_eq!(told(&fixture, asker.as_str()), [message(&fixture, &kept)]);
    assert_eq!(fixture.user_alerts(), []);
}

/// The requests for a kept restart wait for it, whichever restart under way
/// took it.
#[tokio::test]
async fn a_kept_restart_that_joins_another_alerts_its_asker_unless_a_request_hears() {
    for (hears, alerts) in [(true, 0), (false, 1)] {
        let fixture = Fixture::new().await;
        let asker = fixture.workspace("asker").await.id;
        let first = keep(&fixture, None).await;
        drop(take(&fixture, &first, Waiter::Request).await);
        let asked = Recorded {
            asked_by: Some(asker.clone()),
            ..first.recorded.clone()
        };
        let kept = keep_again(&fixture, asked).await;
        assert_ne!(kept.generation, first.generation);
        let waiters = failures(&fixture).waiters;
        let Recorded {
            space_id, asked_by, ..
        } = kept.recorded.clone();
        let request = waiters.wait(&space_id, kept.generation, asked_by, Vec::new());
        let _request = hears.then_some(request);
        let _action = take(&fixture, &kept, Waiter::Action(kept.generation)).await;
        fail(&fixture).await;
        assert_eq!(recorded(&fixture), 0);
        let told = told(&fixture, asker.as_str()).len();
        assert_eq!(told, alerts, "a request hears: {hears}");
        assert_eq!(fixture.user_alerts(), []);
    }
}

/// A request someone else made hears the failure, but not for the space that
/// asked.
#[tokio::test]
async fn a_request_of_another_leaves_the_asker_its_alert() {
    for (by_asker, alerts) in [(true, 0), (false, 1)] {
        for joins in [true, false] {
            let fixture = Fixture::new().await;
            let asker = fixture.workspace("asker").await.id;
            let kept = begin(&fixture, Some(asker.as_str())).await;
            let other = Recorded {
                asked_by: by_asker.then(|| asker.clone()),
                ..kept.recorded.clone()
            };
            let (id, by) = (&other.space_id, other.asked_by.clone());
            let waiters = failures(&fixture).waiters;
            // Either the restart under way took the request, or the kept one.
            let _requests = match joins {
                true => (
                    Some(request(&fixture, &other, None, Waiter::Request).await),
                    None,
                ),
                false => {
                    let waits = waiters.wait(id, kept.generation, by, Vec::new());
                    (None, Some(waits))
                }
            };
            assert_eq!(recorded(&fixture), 1);
            fail(&fixture).await;
            let told = told(&fixture, asker.as_str()).len();
            assert_eq!(told, alerts, "by the asker: {by_asker}, joins: {joins}");
            assert_eq!(fixture.user_alerts(), []);
        }
    }
}

/// The restart could not begin again, as when its wrapper disconnects.
#[tokio::test]
async fn a_request_since_an_undelivered_stop_hears_why_the_restart_did_not_begin_again() {
    let fixture = Fixture::new().await;
    let kept = keep(&fixture, None).await;
    let begun = take(&fixture, &kept, Waiter::Request).await;
    let record::Taken::Begun(attempt, request) = begun else {
        panic!("expected the restart begun");
    };
    let agents = &fixture.agents;
    let undelivered = (agents.store)
        .write(move |tx| record::undelivered(tx, attempt))
        .await
        .unwrap();
    agents.follow_up(&*fixture.daemon, undelivered).await;
    let (generation, failures) = (kept.generation, failures(&fixture));
    let ended = (agents.store)
        .write(move |tx| record::end_kept(tx, generation, Some(REASON), &failures))
        .await
        .unwrap();
    agents.follow_up(&*fixture.daemon, ended).await;
    let error = request.await.unwrap().unwrap_err();
    assert_eq!(error.to_string(), REASON);
    assert_eq!(fixture.user_alerts(), []);
}
