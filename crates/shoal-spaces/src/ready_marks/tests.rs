use crate::forge::items::link::Selection;
use crate::model::ReviewMark;
use crate::notifications::AlertKind;
use crate::scope::Caller;
use crate::stand_in::Fixture;
use shoal_core::test_support::{install_test_script, repository};

use shoal_protocol::space_names::SpaceSelector;

/// The service on a machine alone whose spaces reach no forge and open no
/// PR.
async fn offline() -> Fixture {
    Fixture::supplying(crate::stand_in::CONFIG, |daemon| {
        daemon.alone();
        daemon.items = Box::new(crate::stand_in::items::Offline(daemon.recorded.clone()));
        daemon.pull_requests = Box::new(crate::stand_in::pull_requests::Unopened(
            daemon.recorded.clone(),
        ));
    })
    .await
}

#[tokio::test]
async fn post_ready_hook_receives_marks_and_its_failure_keeps_them() {
    let manager = offline().await;
    let temp = &manager.root;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "hooked".into(), None, None, None)
        .await
        .unwrap();
    let record = temp.path().join("marks");
    let hook = temp.path().join("post-ready");
    install_test_script(
        &hook,
        format!(
            "#!/bin/sh\nprintf '%s %s' \"$SHOAL_HOOK\" \"$SHOAL_REVIEW_MARKS\" > '{}'\nexit 3\n",
            record.display()
        ),
    );
    manager
        .write_local_config(
            &repo.id,
            Some(format!("hooks.post_ready = '{}'\n", hook.display())),
        )
        .await
        .unwrap();
    let marks = manager
        .spaces
        .mark_ready(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            Selection::default(),
            Caller::root(),
        )
        .await
        .unwrap();
    let recorded = std::fs::read_to_string(&record).unwrap();
    let (name, json) = recorded.split_once(' ').unwrap();
    assert_eq!(name, "post_ready");
    assert_eq!(
        serde_json::from_str::<Vec<ReviewMark>>(json).unwrap(),
        marks.marks
    );
    assert_eq!(
        manager
            .spaces
            .workspace_by_id(&workspace.id)
            .await
            .unwrap()
            .review
            .len(),
        1
    );
    let notifications = manager.spaces.notifications.list(true, 10).await.unwrap();
    assert!(
        notifications
            .iter()
            .any(|notification| notification.kind == AlertKind::HookFailed)
    );
}

#[tokio::test]
async fn a_chats_post_ready_hook_gets_the_configured_environment() {
    let manager = offline().await;
    let temp = &manager.root;
    let checkout = repository(temp.path(), "repo");
    let repo = manager.register_repository(checkout.to_str().unwrap().into(), None, None);
    let repo = repo.await.unwrap();
    let chat = manager.chat("planning", "chat", Some(&repo), None).await;
    let record = temp.path().join("environment");
    let hook = temp.path().join("post-ready");
    install_test_script(
        &hook,
        format!(
            "#!/bin/sh\nprintf '%s|%s' \"$GREETING\" \"$SHOAL_SPACE\" > '{}'\n",
            record.display()
        ),
    );
    let config = format!(
        "hooks.post_ready = '{}'\n[env]\nGREETING = 'hello from {{repo}} in {{path}}'\n",
        hook.display()
    );
    manager
        .write_local_config(&repo.id, Some(config))
        .await
        .unwrap();
    let selector = SpaceSelector::id(&chat.id);
    let marked =
        manager
            .spaces
            .mark_ready(&*manager, &selector, Selection::default(), Caller::root());
    marked.await.unwrap();
    let recorded = std::fs::read_to_string(&record).unwrap();
    let expected = format!("hello from repo in {}|{}", repo.path.display(), chat.id);
    assert_eq!(recorded, expected);
}
