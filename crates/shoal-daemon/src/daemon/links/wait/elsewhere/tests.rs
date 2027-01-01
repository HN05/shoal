use anyhow::Result;
use serde_json::json;

use super::super::test_support::register_watch;
use super::super::tests::{CHILD_PR, GRANDCHILD_PR};
use crate::{
    daemon::{
        Manager,
        test_support::{configure, manager, repository},
    },
    forge::updates::{Update, UpdateKind},
    model::Workspace,
    state::AgentState,
};
use shoal_ids::space_ids::SpaceId;
use shoal_links::wait::changes::queue_update;
use shoal_links::wait::elsewhere::EVENT_LIMIT;
use shoal_protocol::{
    hub::{link::Call, routing::Told},
    space_names::SpaceSelector,
};

const KEY: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

async fn below_elsewhere(manager: &Manager, root: &std::path::Path) -> (Workspace, Workspace) {
    configure(manager, "[machine.hub]\nenabled = true\n").await;
    let checkout = repository(root, "repo");
    let repo = (manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None))
    .await
    .unwrap();
    let child = (manager.create_workspace(&repo.id, "child".into(), None, None, None))
        .await
        .unwrap();
    let selector = SpaceSelector::id(&child.id);
    let grandchild = (manager.spaces.create_child(
        manager,
        &selector,
        "grandchild".into(),
        None,
        <_>::default(),
    ))
    .await
    .unwrap();
    let away = json!({
        "name": "away",
        "status": "working", "agent": true, "parent": SpaceId::ROOT,
    });
    let id = child.id.clone();
    (manager.store)
        .write(move |tx| {
            crate::daemon::tree::set_parent(
                tx,
                &id,
                &crate::daemon::tree::Parent::by_id(SpaceId::from("away")),
            )?;
            shoal_hub::test_support::record_machine(tx, "desk", KEY)?;
            shoal_hub::test_support::record_listed_space(tx, "desk", ("away", 90), &away)
        })
        .await
        .unwrap();
    (child, grandchild)
}

async fn queue_comment(manager: &Manager, id: &SpaceId, url: &str, message: String) {
    register_watch(manager, id, url).await;
    let update = Update {
        url: url.to_owned(),
        kind: UpdateKind::Comment,
        delivery: format!("{url} {}", message.len()),
        message,
        check: None,
        workspace: None,
    };
    let id = id.clone();
    (manager
        .store
        .write(move |db| queue_update(db, &id, update).map(drop)))
    .await
    .unwrap();
}

async fn held(manager: &Manager) -> Vec<Told> {
    let calls = shoal_hub::test_support::held_calls(&manager.store.state());
    (calls.into_iter())
        .filter(|(member, _)| member.as_str() == "desk")
        .map(|(_, call)| match call {
            Call::Tell { told } => told,
            call => panic!("the hub held {call:?}"),
        })
        .collect()
}

fn about(told: &[Told]) -> Vec<SpaceId> {
    let about = told
        .iter()
        .map(|told| told.about.as_ref().unwrap().space.clone());
    about.collect()
}

#[tokio::test]
async fn the_hub_holds_the_activity_of_spaces_below_an_offline_coordinator() -> Result<()> {
    let (root, manager) = manager().await;
    let (child, grandchild) = below_elsewhere(&manager, root.path()).await;
    queue_comment(&manager, &child.id, &CHILD_PR, "looks good".into()).await;
    queue_comment(&manager, &grandchild.id, &GRANDCHILD_PR, "one nit".into()).await;

    manager.links.pass_up_delegated_activity(&*manager).await?;

    let told = held(&manager).await;
    assert_eq!(about(&told), [child.id.clone(), grandchild.id.clone()]);
    for (told, url) in told.iter().zip([&*CHILD_PR, &*GRANDCHILD_PR]) {
        assert_eq!(told.above, SpaceId::from("away"));
        assert!(text(told).contains(url.as_str()), "{}", text(told));
    }
    manager.links.pass_up_delegated_activity(&*manager).await?;
    assert_eq!(held(&manager).await.len(), 2);
    Ok(())
}

#[tokio::test]
async fn activity_too_large_for_one_event_goes_in_several() -> Result<()> {
    let (root, manager) = manager().await;
    let (child, _) = below_elsewhere(&manager, root.path()).await;
    let long = "a".repeat(2 * EVENT_LIMIT);
    queue_comment(&manager, &child.id, &CHILD_PR, long).await;
    queue_comment(&manager, &child.id, &CHILD_PR, "short".into()).await;

    manager.links.pass_up_delegated_activity(&*manager).await?;
    let first = held(&manager).await;
    assert_eq!(first.len(), 1);
    assert!(
        text(&first[0]).len() <= EVENT_LIMIT,
        "{}",
        text(&first[0]).len()
    );

    manager.links.pass_up_delegated_activity(&*manager).await?;
    let told = held(&manager).await;
    assert_eq!(told.len(), 2);
    assert!(text(&told[1]).ends_with("short"), "{}", text(&told[1]));
    Ok(())
}

#[tokio::test]
async fn a_space_with_its_own_agent_keeps_its_activity() -> Result<()> {
    let (root, manager) = manager().await;
    let (child, grandchild) = below_elsewhere(&manager, root.path()).await;
    queue_comment(&manager, &grandchild.id, &GRANDCHILD_PR, "mine".into()).await;
    let selector = SpaceSelector::id(&grandchild.id);
    (manager
        .agents
        .set_agent_state(&*manager, &selector, AgentState::Working, None, None))
    .await?;
    queue_comment(&manager, &child.id, &CHILD_PR, "theirs".into()).await;

    manager.links.pass_up_delegated_activity(&*manager).await?;

    assert_eq!(about(&held(&manager).await), [child.id]);
    Ok(())
}

#[tokio::test]
async fn activity_stays_on_the_cursor_while_the_hub_cannot_be_reached() -> Result<()> {
    let (root, manager) = manager().await;
    let (child, _) = below_elsewhere(&manager, root.path()).await;
    configure(&manager, "").await;
    (manager.store)
        .write(|tx| {
            let hub = ("https://hub.example.com", KEY);
            shoal_hub::test_support::save_membership(tx, "here", "laptop", hub)
        })
        .await?;
    queue_comment(&manager, &child.id, &CHILD_PR, "while away".into()).await;

    manager.links.pass_up_delegated_activity(&*manager).await?;

    let outbox = shoal_hub::test_support::outbox_len(&manager.store.state());
    assert_eq!(outbox, 0);
    let state = manager.store.state();
    let pending = state.dump()?.into_iter();
    assert_eq!(
        pending
            .filter(|(kind, ..)| *kind == "pending_updates")
            .count(),
        1
    );
    Ok(())
}

fn text(told: &shoal_protocol::hub::routing::Told) -> String {
    told.record.texts().1
}
