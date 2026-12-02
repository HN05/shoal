use crate::scope::Caller;
use crate::stand_in::Fixture;
use shoal_protocol::protocol::AlertTarget;

use super::MarkedAlert;

/// Alerts as turns' marks keep them, which take every part of their shape.
pub(super) fn marked_alerts() -> Vec<MarkedAlert> {
    let samples = serde_json::json!([
        {"to": "up", "recipients": {"kind": "user"},
            "attachments": [{"path": "/work/report.md", "title": "Report"}, {"path": "/work/b"}]},
        {"to": "up", "recipients": {"kind": "coordinator",
            "space": {"number": 2, "id": "parent", "name": "parent"}}},
        {"to": "up", "recipients": {"kind": "above"}},
        {"to": {"space": {"space": "child"}}, "recipients": {"kind": "space",
            "space": {"number": 3, "id": "child", "name": "child"}, "machine": "laptop"}},
        {"to": {"space": {"space": "child"}}, "recipients": {"kind": "space",
            "space": {"number": 3, "id": "child", "name": "child"}}},
        {"to": {"all": {"repository": {"id": "repo"}}},
            "recipients": {"kind": "all", "repository": "repo"}},
        {"to": {"all": {"repository": "shoal"}}, "recipients": {"kind": "all"}},
        {"to": {"all": {"repository": {"value": "../shoal", "path": "/work/shoal"}}},
            "recipients": {"kind": "all"}},
        {"to": {"all": {}}, "recipients": {"kind": "all"}},
    ]);
    serde_json::from_value(samples).unwrap()
}

#[tokio::test]
async fn only_the_agent_of_a_space_marks_its_turn() {
    let manager = Fixture::new().await;
    let repo = manager.repository("repo").await;
    let parent = manager
        .create_workspace(&repo.id, "parent".into(), None, None, None)
        .await
        .unwrap();
    manager.run_agent(&parent.id).await;
    let user =
        manager
            .spaces
            .mark_chat_alert(&*manager, Caller::root(), AlertTarget::Up, Vec::new());
    assert!(user.await.is_err());
    // A process of the space that runs no agent.
    let command = Caller::of_space(parent.id.clone());
    let marked = (manager.spaces).mark_chat_alert(&*manager, &command, AlertTarget::Up, Vec::new());
    assert!(marked.await.is_err());
}

#[tokio::test]
async fn a_coordinator_posts_in_its_chat_only_in_threads_it_takes_part_in() {
    use shoal_daemon_base::callers::ScopedExecution;
    use shoal_protocol::space_names::SpaceSelector;
    use shoal_protocol::threads::{NewPost, ThreadKind, ThreadNumber, ThreadOpening};
    let manager = Fixture::new().await;
    let repo = manager.repository("repo").await;
    let parent = manager
        .create_workspace(&repo.id, "parent".into(), None, None, None)
        .await
        .unwrap();
    let selector = SpaceSelector::id(&parent.id);
    let child = (manager.spaces)
        .create_child(
            &*manager,
            &selector,
            "child".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();
    let execution = manager.run_agent(&parent.id).await;
    // The child holds the thread, which its coordinator reads and posts in
    // with `send`, but not from its chat.
    let holder = SpaceSelector::id(&child.id);
    let thread = manager.coordination.open_thread(
        &*manager,
        Caller::root(),
        ThreadOpening::named("Which database?"),
        Some(ThreadKind::Question),
        Some(&holder),
    );
    let thread = thread.await.unwrap();
    let post = NewPost {
        text: "Which port?".into(),
        ..NewPost::default()
    };
    let number = ThreadNumber::Full(thread.number);
    (manager.coordination)
        .post_to_thread(
            &*manager,
            Caller::root(),
            number,
            post,
            Vec::new(),
            Vec::new(),
            Vec::new(),
        )
        .await
        .unwrap();
    let agent = Caller {
        execution: Some(ScopedExecution {
            id: execution,
            kind: shoal_protocol::executions::ExecutionKind::Command,
            agent_execution: None,
        }),
        ..Caller::of_space(parent.id.clone())
    };
    let marked = manager
        .spaces
        .mark_chat_post(&*manager, &agent, &selector, number);
    assert!(marked.await.is_err());
}

#[tokio::test]
async fn a_prompt_that_drops_an_alert_mark_tells_the_agent_it_went_unsent() {
    use crate::follow_ups::FollowUps;
    use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
    use shoal_store::test_support::seeds;
    let manager = Fixture::new().await;
    let id = SpaceId::from("c");
    let alert = marked_alerts().remove(0);
    let shown = shoal_protocol::chat_marks::ChatMark::Alert {
        to: alert.recipients.clone(),
    };
    let space = id.clone();

    let (answered, unmarked) = (manager.store)
        .write(move |tx| {
            seeds::bare_space(tx, &space)?;
            let running = crate::state::ExecutionState::Running;
            seeds::bare_execution(tx, "turn", &space, running)?;
            let turn = ExecutionId::from("turn");
            super::put(tx, &turn, &super::Mark::Alert(alert))?;
            let answered = super::answered(tx, &space, &turn)?;
            Ok((answered, super::answered(tx, &space, &turn)?))
        })
        .await
        .unwrap();

    let why = "the user's prompt answered your turn";
    let told = FollowUps::call(super::unsent(&id, &shown, why));
    assert_eq!(answered, told);
    assert_eq!(unmarked, FollowUps::default());
}
