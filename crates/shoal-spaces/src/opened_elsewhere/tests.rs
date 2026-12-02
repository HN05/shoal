use shoal_protocol::events::{AgentEvent, EventKind};

use crate::model::Space;
use crate::stand_in::Fixture;

async fn start_agent(manager: &Fixture, space: &Space) {
    let agent: AgentEvent = serde_json::from_value(serde_json::json!({
        "name": "claude", "execution_id": null, "mode": "chat", "exit_code": null,
    }))
    .unwrap();
    let (store, kind) = (&manager.store, EventKind::AgentStarted);
    shoal_daemon_base::events::record_agent(store, &space.id, kind, agent).await;
}

#[tokio::test]
async fn only_a_disposable_space_no_agent_started_in_wrote_nothing_elsewhere() {
    let manager = Fixture::new().await;
    let repo = manager.repository("repo").await;
    let job = manager
        .create_workspace(&repo.id, "job".into(), None, None, None)
        .await
        .unwrap();
    let mut job = Space::from(job);
    job.disposable = true;
    let lasting = manager.chat("lead", "chat", None, None).await;

    assert!(manager.spaces.wrote_nothing_elsewhere(&job).await);
    assert!(!manager.spaces.wrote_nothing_elsewhere(&lasting).await);
}

#[tokio::test]
async fn a_disposable_space_an_agent_started_in_may_have_written_elsewhere() {
    let manager = Fixture::new().await;
    let scratch = manager.disposable_chat("scratch", None, None).await;

    start_agent(&manager, &scratch).await;

    assert!(!manager.spaces.wrote_nothing_elsewhere(&scratch).await);
}

#[tokio::test]
async fn a_disposable_chat_keeps_its_agents_start_through_its_conversion() {
    let manager = Fixture::new().await;
    let repo = manager.repository("repo").await;
    let scratch = manager.disposable_chat("scratch", Some(&repo), None).await;
    manager.run_agent(&scratch.id).await;
    start_agent(&manager, &scratch).await;
    let converting = crate::conversions::Converting {
        chat: scratch.clone(),
        mode: crate::config::modes::ModeName::DEFAULT,
        carrying: Default::default(),
    };
    (manager.spaces)
        .create_converted_workspace(
            &*manager,
            converting,
            "scratch".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();

    let converted = manager.spaces.space_by_id(&scratch.id).await.unwrap();
    assert!(converted.worktree().is_some() && converted.disposable);
    assert!(!manager.spaces.wrote_nothing_elsewhere(&converted).await);
}

#[tokio::test]
async fn closing_the_threads_a_space_opened_runs_what_coordination_returns() {
    use crate::follow_ups::{FollowUp, FollowUps};
    let manager = Fixture::new().await;
    let opener = manager.chat("lead", "chat", None, None).await.id;
    let records = manager.spaces.records.clone();

    let closed = (manager.store)
        .write(move |tx| {
            let cause = shoal_protocol::threads::CloseCause::Removal;
            super::close_opened(tx, &*records, &opener, cause)
        })
        .await
        .unwrap();

    // Closing threads wakes the waits for a post, whatever it closed.
    let threads = shoal_daemon_base::signals::Wake::Threads;
    let closing = shoal_coordination::follow_ups::FollowUps::wake(threads);
    assert_eq!(closed, FollowUps::call(FollowUp::Coordination(closing)));
}
