use super::*;
use crate::stand_in::Fixture;

/// Waits for the space to be told `count` times.
async fn announced(fixture: &Fixture, count: usize) {
    while fixture.world.announced() < count {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn every_space_with_watches_is_read_again_after_a_commit() {
    let fixture = Fixture::new().await;
    fixture.world.add("three", "s3", &[]);
    fixture.world.reach("s3", &["three"]);
    let keeper = tokio::spawn(fixture.watches.clone().keep(fixture.world.clone()));
    fixture.save("s3").await;
    while fixture.listed().await[0].members.is_none() {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    fixture.world.event("three", "linked: pr1");
    // Any commit may have changed what a watch reads.
    fixture.save("s3").await;
    fixture.save_on("s3", r#"["changed"]"#).await;
    announced(&fixture, 1).await;
    assert_eq!(fixture.read().await.len(), 1);

    fixture.done(1).await;
    fixture.world.event("three", "linked: pr2");
    fixture.undo();
    fixture.save("s3").await;
    announced(&fixture, 2).await;
    assert!(fixture.read().await[0].starts_with("What your saved watches saw while"));
    keeper.abort();
}
