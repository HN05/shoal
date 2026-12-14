use shoal_protocol::{
    priority::Priority,
    space_names::{SpaceName, SpaceSelector},
};

use crate::stand_in::Fixture;

/// A machine whose claim of each pooled start a crash cut off, with a chat
/// of its.
async fn unsettled() -> (Fixture, crate::model::Space) {
    let manager = Fixture::supplying(crate::stand_in::CONFIG, |supplied| {
        supplied.alone();
        supplied.pool_records = Box::new(crate::stand_in::pool_records::Unsettled);
    })
    .await;
    let chat = manager.chat("pooled", "chat", None, None).await;
    (manager, chat)
}

fn refused<T: std::fmt::Debug>(result: anyhow::Result<T>) {
    let error = format!("{:#}", result.unwrap_err());
    assert!(error.contains("recorded again"), "{error}");
}

/// A recording run again would replace the name.
#[tokio::test]
async fn an_unsettled_pooled_space_keeps_its_name() {
    let (manager, chat) = unsettled().await;
    let name = SpaceName::parse("renamed").unwrap();
    let selector = SpaceSelector::id(&chat.id);
    refused(manager.spaces.rename_space(&selector, &name).await);
    let space = manager.spaces.space_by_id(&chat.id).await.unwrap();
    assert_eq!(space.name.as_str(), "pooled");
}

#[tokio::test]
async fn an_unsettled_pooled_space_refuses_a_combined_blocker_edit() {
    let (manager, chat) = unsettled().await;
    refused(
        manager
            .spaces
            .set_space(
                &*manager,
                crate::scope::Caller::root(),
                &SpaceSelector::id(&chat.id),
                shoal_protocol::protocol::SpaceChange {
                    name: Some("renamed".into()),
                    priority: Some(Priority::URGENT),
                    add_blocker: vec!["https://forge.example/team/app/pulls/17".into()],
                    ..Default::default()
                },
            )
            .await,
    );
    assert_eq!(manager.spaces.priority_set_on(&chat.id), None);
    let space = manager.spaces.space_by_id(&chat.id).await.unwrap();
    assert_eq!(space.name, chat.name);
    assert_eq!(space.progress, chat.progress);
}

/// A move would take the space a recording run again replaces, which
/// would then run its start twice.
#[tokio::test]
async fn an_unsettled_pooled_space_stays_unmoved() {
    let (manager, chat) = unsettled().await;
    let file = manager.root.path().join("pooled.shoal");
    let selector = SpaceSelector::id(&chat.id);
    let all = crate::removal::UnsavedWork::All;
    let carrying = crate::transfer::Carrying::Subtree;
    let moved = manager
        .move_to_file(&selector, all, file.clone(), &carrying)
        .await;
    refused(moved.map(|_| ()));
    assert!(!file.exists(), "no package was written");
    assert!(manager.spaces.space_by_id(&chat.id).await.is_ok());
}

/// A new space records the priority it starts at, though its claim is yet
/// to settle: the claim records it.
#[tokio::test]
async fn a_new_space_records_its_priority_while_its_claim_settles() {
    let (manager, chat) = unsettled().await;
    (manager
        .spaces
        .give_priority(&chat.id, Some(Priority::URGENT)))
    .await
    .unwrap();
    assert_eq!(
        manager.spaces.priority_set_on(&chat.id),
        Some(Priority::URGENT)
    );
}
