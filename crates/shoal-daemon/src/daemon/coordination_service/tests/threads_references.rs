use shoal_protocol::protocol::AlertTarget;
use shoal_protocol::references::{Mention, WrittenIn};
use shoal_protocol::space_names::SpaceSelector;

use crate::daemon::scope::Caller;

use super::threads::{caller, full, open, post, tree};

#[tokio::test]
async fn a_post_resolves_its_references_in_the_writers_space() {
    let tree = tree().await;
    let (manager, child) = (&tree.manager, caller(&tree.child));
    let thread = open(manager, &child, None).await;
    let text = format!(
        "Ask [[s{}]] about [[{}]]",
        tree.sibling.number.get(),
        thread.number.thread()
    );
    let posted = manager
        .coordination
        .post_to_thread(
            &**manager,
            &child,
            full(&thread),
            post(&text),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            &WrittenIn::HERE,
        )
        .await
        .unwrap();

    let mentions: Vec<&Mention> = posted.posts.last().unwrap().mentions().collect();
    let [sibling, own] = mentions[..] else {
        panic!("{mentions:?}");
    };
    assert_eq!(
        sibling.entities[0].name.as_deref(),
        Some(tree.sibling.name.as_str())
    );
    let numbers = &own.entities[0].numbers;
    assert!(
        numbers.contains(&thread.number.thread()),
        "the writer's own number is one the thread keeps: {numbers:?}"
    );
    assert_eq!(
        numbers.len(),
        2,
        "the opener and the holder number it: {numbers:?}"
    );
}

#[tokio::test]
async fn a_reference_to_no_entity_refuses_the_post() {
    let tree = tree().await;
    let (manager, child) = (&tree.manager, caller(&tree.child));
    let thread = open(manager, &child, None).await;
    let refused = manager
        .coordination
        .post_to_thread(
            &**manager,
            &child,
            full(&thread),
            post("Ask [[s9999]]"),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            &WrittenIn::HERE,
        )
        .await
        .unwrap_err();
    assert!(format!("{refused:#}").contains("[[s9999]]"), "{refused:#}");
}

#[tokio::test]
async fn the_users_post_and_alert_resolve_their_references_in_their_directorys_workspace() {
    let tree = tree().await;
    let manager = &tree.manager;
    let thread = open(manager, Caller::root(), Some(&tree.child)).await;
    let posted = manager
        .coordination
        .post_to_thread(
            &**manager,
            Caller::root(),
            full(&thread),
            post("Ask [[s.]]"),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            &WrittenIn::Here(Some(tree.sibling.path.clone())),
        )
        .await
        .unwrap();
    let mentions: Vec<&Mention> = posted.posts.last().unwrap().mentions().collect();
    let [sibling] = mentions[..] else {
        panic!("{mentions:?}");
    };
    assert_eq!(
        sibling.entities[0].name.as_deref(),
        Some(tree.sibling.name.as_str())
    );

    let to = AlertTarget::Space {
        space: SpaceSelector::id(&tree.sibling.id),
    };
    let in_child = WrittenIn::Here(Some(tree.child.path.clone()));
    let sent = manager.coordination.send_alert(
        &**manager,
        Caller::root(),
        to,
        crate::daemon::alerts::Outgoing {
            written_in: in_child,
            ..crate::daemon::alerts::Outgoing::text("Rebase onto [[s.]]".into())
        },
    );
    sent.await.unwrap();
    let state = manager.store.state();
    let kept = shoal_daemon_base::alerts::of_recipient(&state, Some(&tree.sibling.id));
    let names: Vec<Option<&str>> = (kept.iter())
        .flat_map(|kept| kept.references())
        .flat_map(|mention| &mention.entities)
        .map(|entity| entity.name.as_deref())
        .collect();
    assert_eq!(names, [Some(tree.child.name.as_str())]);
}
