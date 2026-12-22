use shoal_core::agent_tiers::Continues;
use shoal_daemon_base::alerts::NewAlert;
use shoal_protocol::space_names::SpaceSelector;

use super::*;
use crate::model::Workspace;
use crate::stand_in::Fixture;
use crate::turn_retry::FailedTurn;
use crate::turn_retry::store::StoredRetry;

const NOW: UnixTime = UnixTime::from_seconds(1_800_000_000);
const HOURS: Duration = Duration::from_secs(3 * 60 * 60);
const MINUTE: Duration = Duration::from_secs(60);

/// A retry of a turn that failed on `failure`, due once a reset `lifts_in`
/// passes, when it `knows` the reset, else after a backoff that long.
fn recorded(failure: TurnFailure, lifts_in: Duration, knows: bool) -> Recorded {
    let reset = NOW + lifts_in;
    Recorded {
        space: "space".into(),
        execution: "agent".into(),
        delivered: false,
        retry: StoredRetry {
            failure,
            attempt: 1,
            due_at: reset + RESET_MARGIN,
            resets_at: knows.then_some(reset),
            limit: None,
        },
    }
}

#[test]
fn a_far_reset_or_an_exhausted_proxy_limit_is_a_usage_limit() {
    let far = recorded(TurnFailure::RateLimited, HOURS, true);
    assert_eq!(
        usage_limit(&far, None, NOW),
        Some(UsageLimit {
            until: Some(NOW + HOURS)
        })
    );
    let short = recorded(TurnFailure::RateLimited, MINUTE, true);
    assert_eq!(usage_limit(&short, None, NOW), None);
    let exhausted = usage_limit(&short, Some(ServiceLimit::Exhausted), NOW);
    assert_eq!(
        exhausted,
        Some(UsageLimit {
            until: Some(NOW + MINUTE)
        })
    );
}

#[test]
fn a_backoff_is_no_known_reset() {
    let backoff = recorded(TurnFailure::RateLimited, HOURS, false);
    assert_eq!(usage_limit(&backoff, None, NOW), None);
    let exhausted = usage_limit(&backoff, Some(ServiceLimit::Exhausted), NOW);
    assert_eq!(exhausted, Some(UsageLimit { until: None }));
}

#[test]
fn other_failures_and_delivered_retries_switch_nothing() {
    let overloaded = recorded(TurnFailure::Overloaded, HOURS, true);
    assert_eq!(
        usage_limit(&overloaded, Some(ServiceLimit::Exhausted), NOW),
        None
    );
    let delivered = Recorded {
        delivered: true,
        ..recorded(TurnFailure::RateLimited, HOURS, true)
    };
    assert_eq!(usage_limit(&delivered, None, NOW), None);
}

/// Claude Code profiles `claude` and `personal` that retry turns, `sh`
/// standing in for the tool, with `switch` and `ranking` under `[agents]`.
fn config(ranking: &str, switch: &str) -> String {
    format!(
        "[agents]\nranking = {ranking}\nswitch = '{switch}'\n\
         [agents.profiles.claude]\ncommand = ['sh']\nretry = true\n\
         [agents.profiles.personal]\nbase = 'claude'\n"
    )
}

/// A workspace whose `claude` agent runs as execution `agent`.
async fn limited_agent(config: &str) -> (Fixture, Workspace) {
    let fixture = Fixture::with_config(config).await;
    let workspace = fixture.workspace("agent").await;
    fixture
        .execution(&workspace, "agent", Some(Agent::from("claude")))
        .await;
    (fixture, workspace)
}

/// Report that the agent's turn failed on a rate limit that resets in
/// `resets_in`.
async fn fail(fixture: &Fixture, workspace: &Workspace, resets_in: Duration) {
    let failed = FailedTurn {
        failure: TurnFailure::RateLimited,
        resets_at: Some(UnixTime::now() + resets_in),
    };
    (fixture.agents)
        .report_turn_failure(
            &*fixture.daemon,
            &SpaceSelector::id(&workspace.id),
            failed,
            Some("agent".into()),
            None,
            Default::default(),
            None,
        )
        .await
        .unwrap();
}

fn notified(fixture: &Fixture, kind: AlertKind) -> Vec<String> {
    let notified = fixture.recorded.notified.lock().unwrap();
    (notified.iter())
        .filter(|(notified, _)| *notified == kind)
        .map(|(_, message)| message.clone())
        .collect()
}

#[tokio::test]
async fn a_turn_failing_on_a_usage_limit_moves_the_agent_to_the_next_profile() {
    let (fixture, workspace) = limited_agent(&config("[['claude', 'personal']]", "any")).await;

    fail(&fixture, &workspace, HOURS).await;

    let switched = fixture.recorded.switched.lock().unwrap().clone();
    assert_eq!(
        switched,
        [(
            workspace.id.clone(),
            Agent::from("personal"),
            Continues::Resumes
        )]
    );
    let state = fixture.agents.store.state();
    assert!(crate::turn_retry::store::get(&state, &workspace.id).is_none());
    let alerts = notified(&fixture, AlertKind::AgentSwitched);
    let [alert] = alerts.as_slice() else {
        panic!("one switch alert: {alerts:?}");
    };
    assert!(alert.contains("claude → personal"), "{alert}");
}

#[tokio::test]
async fn a_short_rate_limit_keeps_the_agent_on_its_profile() {
    let (fixture, workspace) = limited_agent(&config("[['claude', 'personal']]", "any")).await;

    fail(&fixture, &workspace, MINUTE).await;

    assert!(fixture.recorded.switched.lock().unwrap().is_empty());
    let state = fixture.agents.store.state();
    assert!(crate::turn_retry::store::get(&state, &workspace.id).is_some());
}

#[tokio::test]
async fn a_user_s_message_that_no_profile_can_take_waits_and_the_user_hears_once() {
    let (fixture, workspace) = limited_agent(&config("[['claude', 'personal']]", "off")).await;
    fail(&fixture, &workspace, HOURS).await;
    let from_user = || NewAlert {
        sender: shoal_protocol::alerts::Sender::User,
        wakes: true,
        ..NewAlert::shoal(AlertKind::Message, Default::default(), "Status?".into())
    };

    for _ in 0..2 {
        (fixture.agents)
            .queue_alert(&*fixture.daemon, &workspace.id, from_user(), true)
            .await
            .unwrap();
    }

    let daemon = &*fixture.daemon;
    for _ in 0..2 {
        let agents = &fixture.agents;
        agents
            .switch_before_wake(daemon, &workspace.id)
            .await
            .unwrap();
        assert!(agents.wakes_held(&workspace.id).await.unwrap());
    }
    assert!(fixture.recorded.switched.lock().unwrap().is_empty());
    let alerts = notified(&fixture, AlertKind::AgentLimited);
    let [alert] = alerts.as_slice() else {
        panic!("one limit alert: {alerts:?}");
    };
    assert!(alert.contains("claude's usage limit until"), "{alert}");
}

#[tokio::test]
async fn a_user_s_thread_post_switches_the_agent_to_a_lower_tier_before_it_wakes() {
    let (fixture, workspace) = limited_agent(&config("['claude', 'personal']", "any")).await;
    // Under `switch_after_minutes`, so the failed turn waits on its profile.
    fail(&fixture, &workspace, 20 * MINUTE).await;
    assert!(fixture.recorded.switched.lock().unwrap().is_empty());
    let post = NewAlert {
        sender: shoal_protocol::alerts::Sender::User,
        wakes: true,
        ..NewAlert::shoal(AlertKind::ThreadPosted, Default::default(), "Go on".into())
    };
    let (id, records) = (workspace.id.clone(), fixture.records.clone());
    (fixture.agents.store)
        .write(move |tx| {
            let queued = crate::messages::offer_in(tx, &*records, &id, &post, false)?;
            queued
                .map(drop)
                .map_err(|refused| anyhow::anyhow!("{refused}"))
        })
        .await
        .unwrap();

    (fixture
        .agents
        .switch_before_wake(&*fixture.daemon, &workspace.id))
    .await
    .unwrap();

    let switched = fixture.recorded.switched.lock().unwrap().clone();
    assert_eq!(
        switched,
        [(
            workspace.id.clone(),
            Agent::from("personal"),
            Continues::Resumes
        )]
    );
}
