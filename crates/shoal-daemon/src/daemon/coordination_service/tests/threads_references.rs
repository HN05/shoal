use shoal_protocol::references::Mention;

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
        )
        .await
        .unwrap_err();
    assert!(format!("{refused:#}").contains("[[s9999]]"), "{refused:#}");
}
