use crate::scope::Caller;
use crate::stand_in::Fixture;
use shoal_protocol::protocol::AlertTarget;
use shoal_protocol::references::WrittenIn;

use super::{Mark, StoredMark};

pub(super) fn marks() -> Vec<StoredMark> {
    let samples = serde_json::json!([
        {"execution_id": "run-0", "alert": {"to": "up", "recipients": {"kind": "user"},
            "attachments": [{"path": "/work/report.md", "title": "Report"}, {"path": "/work/b"}]}},
        {"execution_id": "run-1", "alert": {"to": "up", "recipients": {"kind": "coordinator",
            "space": {"number": 2, "id": "parent", "name": "parent"}}}},
        {"execution_id": "run-2", "alert": {"to": "up", "recipients": {"kind": "coordinator_on_another_machine"}}},
        {"execution_id": "run-3", "alert": {"to": {"space": {"space": "child"}},
            "recipients": {"kind": "space",
                "space": {"number": 3, "id": "child", "name": "child"}, "machine": "laptop"}}},
        {"execution_id": "run-4", "alert": {"to": {"space": {"space": "child"}},
            "recipients": {"kind": "space",
                "space": {"number": 3, "id": "child", "name": "child"}}}},
        {"execution_id": "run-5", "alert": {"to": {"spaces": {"spaces": []}},
            "recipients": {"kind": "spaces", "spaces": []}}},
        {"execution_id": "run-6", "alert": {"to": {"spaces": {"spaces": []}},
            "recipients": {"kind": "spaces", "spaces": []}}},
        {"execution_id": "run-7", "alert": {"to": {"spaces": {"spaces": []}},
            "recipients": {"kind": "spaces", "spaces": []}}},
        {"execution_id": "run-8", "alert": {"to": {"spaces": {"spaces": []}},
            "recipients": {"kind": "spaces", "spaces": []}}},
        {"execution_id": "run-9", "post": 1},
        {"execution_id": "run-10", "alert": {"to": {"spaces": {"spaces": ["child", "sibling"]}},
            "recipients": {"kind": "spaces", "spaces": [
                {"number": 3, "id": "child", "name": "child"},
                {"number": 4, "id": "sibling", "name": "sibling"},
            ]}, "wake": true}},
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
    let user = manager.spaces.mark_chat_alert(
        &*manager,
        Caller::root(),
        AlertTarget::Up,
        Vec::new(),
        false,
    );
    assert!(user.await.is_err());
    let command = Caller::of_space(parent.id.clone());
    let marked =
        (manager.spaces).mark_chat_alert(&*manager, &command, AlertTarget::Up, Vec::new(), false);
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
    let holder = SpaceSelector::id(&child.id);
    let thread = manager.coordination.open_thread(
        &*manager,
        Caller::root(),
        ThreadOpening::named("Which database?"),
        Some(ThreadKind::Question),
        Some(&holder),
        &WrittenIn::HERE,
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
            &WrittenIn::HERE,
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
async fn a_prompt_that_drops_an_alert_mark_tells_the_agent_with_its_reply() {
    use shoal_daemon_base::alerts::AlertKind;
    use shoal_ids::execution_ids::ExecutionId;
    use shoal_protocol::space_names::SpaceSelector;
    use shoal_store::test_support::seeds;
    let manager = Fixture::supplying(crate::stand_in::CONFIG, |supplied| supplied.alone()).await;
    let chat = manager.chat("planning", "chat", None, None).await;
    let Mark::Alert(alert) = marks().remove(0).mark else {
        panic!("the first sample marks an alert");
    };
    let (space, turn) = (chat.id.clone(), ExecutionId::from("turn"));
    let marked = turn.clone();
    (manager.store)
        .write(move |tx| {
            let running = crate::state::ExecutionState::Running;
            seeds::bare_execution(tx, "turn", &space, running)?;
            super::put(tx, &marked, &Mark::Alert(alert))?;
            Ok(())
        })
        .await
        .unwrap();

    let selector = SpaceSelector::id(&chat.id);
    let prompt = Some("Go on".to_owned());
    (manager
        .spaces
        .reply_in_chat(&*manager, &selector, Some(&turn), prompt))
    .await
    .unwrap();

    let state = manager.store.state();
    let told = shoal_daemon_base::alerts::unread_of(&state, Some(&chat.id));
    let told: Vec<_> = told.into_iter().map(|alert| alert.resent()).collect();
    let [unsent] = told.as_slice() else {
        panic!("the agent was told {told:?}");
    };
    assert_eq!(unsent.kind, AlertKind::ChatMessageUnsent);
    let why = "the user's prompt answered your turn";
    assert!(unsent.message.contains(why), "{}", unsent.message);
}
