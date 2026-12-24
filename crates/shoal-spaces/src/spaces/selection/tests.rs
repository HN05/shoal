use crate::removal::{InspectionPolicy, UnsavedWork};
use crate::stand_in::Fixture;
use shoal_core::test_support::repository;
use shoal_protocol::space_names::SpaceSelector;

#[tokio::test]
async fn a_stored_id_never_selects_a_space_by_name() {
    let manager = Fixture::new().await;
    let temp = &manager.root;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    manager
        .create_workspace(&repo.id, "worker".into(), None, None, None)
        .await
        .unwrap();
    assert!(
        manager
            .spaces
            .space(&manager.named("worker").await)
            .await
            .is_ok()
    );
    assert!(
        manager
            .spaces
            .space(&SpaceSelector::Id("worker".into()))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn a_removed_workspace_keeps_no_number() {
    let manager = Fixture::new().await;
    let temp = &manager.root;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let worker = manager
        .create_workspace(&repo.id, "worker".into(), None, None, None)
        .await
        .unwrap();
    let number = SpaceSelector::Number(worker.number);
    (manager.spaces.remove_selected(
        &*manager,
        &number,
        UnsavedWork::default(),
        InspectionPolicy::GitOnly,
    ))
    .await
    .unwrap();
    assert!(manager.spaces.space(&number).await.is_err());
    assert!(manager.restore_workspace(&number).await.is_err());
    manager
        .restore_workspace(&manager.named("worker").await)
        .await
        .unwrap();
}

#[tokio::test]
async fn space_0_is_selected_neither_by_number_nor_by_id() {
    let manager = Fixture::new().await;
    let root = shoal_ids::space_ids::SpaceId::root();
    for selector in [SpaceSelector::Number(0.into()), SpaceSelector::id(&root)] {
        let refusal = manager
            .spaces
            .space(&selector)
            .await
            .unwrap_err()
            .to_string();
        assert!(refusal.contains("stands for the user"), "{refusal}");
        assert!(
            manager
                .spaces
                .held_space_id(&selector)
                .await
                .unwrap()
                .is_none()
        );
    }
}

#[tokio::test]
async fn the_system_space_is_never_selected_and_no_removal_takes_it() {
    let manager = Fixture::new().await;
    let system = SpaceSelector::id(&shoal_ids::space_ids::SpaceId::system());
    let refusal = (manager.spaces.space(&system).await)
        .unwrap_err()
        .to_string();
    assert!(refusal.contains("the system space"), "{refusal}");
    assert!(
        (manager.spaces.held_space_id(&system).await)
            .unwrap()
            .is_none()
    );
    let unsaved = UnsavedWork::default();
    let removal = crate::lifecycle::Removal::Manual {
        unsaved: &unsaved,
        inspection: InspectionPolicy::GitOnly,
        release_holds: true,
        taking: None,
        for_repository: false,
        moved: None,
        lives_on: false,
    };
    let refusal = (manager.spaces.remove(&*manager, &system, removal).await)
        .unwrap_err()
        .to_string();
    assert!(refusal.contains("the system space"), "{refusal}");
}

#[test]
fn another_machine_s_task_space_is_refused_where_its_spaces_are_found() {
    let machine: shoal_protocol::hub::Member = serde_json::from_value(serde_json::json!({
        "id": "m2", "number": 2, "kind": "machine", "name": "m2", "joined_at": 0,
        "connected": true, "hub": false,
    }))
    .unwrap();
    let listed = |task: Option<&str>| -> shoal_protocol::hub::directory::Listed {
        serde_json::from_value(serde_json::json!({
            "machine": "m2",
            "id": "s",
            "number": 9,
            "name": "seed build",
            "status": "working",
            "parent": shoal_ids::space_ids::SpaceId::ROOT, "reported_at": 0,
            "task": task,
        }))
        .unwrap()
    };
    assert!(super::elsewhere(machine.clone(), listed(None)).is_ok());
    let refused = super::elsewhere(machine, listed(Some("seed_build"))).unwrap_err();
    let refusal = format!("{refused:#}");
    assert!(refusal.contains("space s9 is a seed build"), "{refusal}");
}

#[tokio::test]
async fn a_number_selects_a_workspace_or_a_chat_and_a_command_takes_its_kind() {
    let manager = Fixture::new().await;
    let checkout = repository(manager.root.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let worker = manager
        .create_workspace(&repo.id, "worker".into(), None, None, None)
        .await
        .unwrap();
    let chat = manager.chat("talk", "chat", Some(&repo), None).await;
    let number = SpaceSelector::Number;

    let selected = manager
        .spaces
        .workspace(&number(worker.number))
        .await
        .unwrap();
    assert_eq!(selected.id, worker.id);
    assert_eq!(
        manager.spaces.space(&number(chat.number)).await.unwrap().id,
        chat.id
    );
    assert_eq!(
        manager
            .spaces
            .space(&manager.named("talk").await)
            .await
            .unwrap()
            .id,
        chat.id
    );

    let refused = manager
        .spaces
        .workspace(&number(chat.number))
        .await
        .unwrap_err();
    assert!(refused.to_string().contains("has no worktree"), "{refused}");
    assert!(
        refused.to_string().contains(&format!(
            "{} (talk)",
            shoal_selectors::Selector::from(chat.number)
        )),
        "{refused}"
    );
    let missing = manager.spaces.space(&number(99.into())).await.unwrap_err();
    assert!(missing.to_string().contains("no space s99"), "{missing}");
}

#[tokio::test]
async fn a_space_loaded_alone_is_the_one_a_listing_holds() {
    let manager = Fixture::new().await;
    let checkout = repository(manager.root.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let above = manager.chat("above", "chat", None, None).await;
    manager
        .chat("below", "chat", Some(&repo), Some(&above.id))
        .await;
    manager
        .create_workspace(&repo.id, "worker".into(), None, None, None)
        .await
        .unwrap();
    let listed = manager.spaces.present_spaces(&*manager).await.unwrap();
    assert_eq!(listed.len(), 3);
    for space in listed {
        let selector = SpaceSelector::Number(space.number);
        assert_eq!(
            manager.spaces.select_space_id(&selector).await.unwrap(),
            space.id
        );
        assert_eq!(manager.spaces.space(&selector).await.unwrap(), space);
    }
}

#[tokio::test]
async fn a_missing_space_is_refused_alike_loaded_or_by_its_id_alone() {
    let manager = Fixture::new().await;
    for selector in [
        SpaceSelector::Number(99.into()),
        SpaceSelector::Number(0.into()),
    ] {
        let loaded = manager.spaces.space(&selector).await.unwrap_err();
        let selected = manager.spaces.select_space_id(&selector).await.unwrap_err();
        assert_eq!(selected.to_string(), loaded.to_string());
    }
}
