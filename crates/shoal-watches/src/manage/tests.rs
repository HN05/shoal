use shoal_protocol::watches::WatchedChange;

use super::*;
use crate::stand_in::{Fixture, path};

async fn watching_three() -> Fixture {
    let fixture = Fixture::new().await;
    fixture.world.add("three", "s3", &[]);
    fixture.world.reach("s3", &["three"]);
    fixture.save("s3").await;
    fixture.look().await;
    fixture
}

#[tokio::test]
async fn saving_a_watch_again_changes_what_it_tells_of_and_keeps_what_it_saw() {
    let fixture = watching_three().await;
    let before = fixture.listed().await;
    fixture.world.event("three", "linked: pr1");
    fixture.save_on("s3", r#"["changed"]"#).await;
    let after = fixture.listed().await;
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].id, before[0].id);
    assert!(!after[0].on.tells(WatchedChange::Added));
    assert_eq!(fixture.told().await.len(), 1, "its position stayed");
}

#[tokio::test]
async fn a_done_space_saves_no_watch() {
    let fixture = watching_three().await;
    fixture.done(1).await;
    let on = WatchedChanges::default();
    let saved = (fixture.watches)
        .save(&*fixture.world, &fixture.owner, vec![path("s3")], &on)
        .await;
    let refused = saved.unwrap_err().to_string();
    assert!(refused.contains("done"), "{refused}");
}

#[tokio::test]
async fn no_watch_ends_unless_each_named_is_saved() {
    let fixture = watching_three().await;
    let paths = [path("s3"), path("s4")];
    let ended = (fixture.watches)
        .end(&*fixture.world, &fixture.owner, &paths)
        .await;
    let refusal = ended.unwrap_err();
    assert_eq!(Reason::of(&refusal), Some(Reason::NotFound));
    assert!(refusal.to_string().contains("s4"), "{refusal}");
    assert_eq!(fixture.listed().await.len(), 1);
}

#[tokio::test]
async fn a_removed_space_takes_its_watches_along() {
    let fixture = watching_three().await;
    let owner = fixture.owner.clone();
    (fixture.watches.store)
        .write(move |tx| shoal_store::test_support::seeds::forget_space(tx, &owner))
        .await
        .unwrap();
    assert_eq!(fixture.watches.list(&*fixture.world, None).await, []);
}

#[tokio::test]
async fn a_space_saves_no_watch_that_could_wake_it_without_end_and_the_user_may() {
    let mut fixture = Fixture::new().await;
    fixture.world.add("owner", "s1", &[]);
    let on = WatchedChanges::default();
    let saved = async |fixture: &Fixture, text: &str| {
        (fixture.watches)
            .save(&*fixture.world, &fixture.owner, vec![path(text)], &on)
            .await
    };
    for text in ["s1", "s1/progress", "s:idle/pr", "m/agents"] {
        let refused = saved(&fixture, text).await.unwrap_err().to_string();
        assert!(refused.starts_with(text), "{refused}");
    }
    saved(&fixture, "s1/pr").await.unwrap();
    assert_eq!(fixture.listed().await.len(), 1);

    fixture.owner = SpaceId::root();
    for text in ["s1", "s:idle/pr", "m/agents"] {
        saved(&fixture, text).await.unwrap();
    }
}
