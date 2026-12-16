use shoal_ids::space_ids::SpaceId;
use shoal_selectors::{Kind, references};

use super::*;
use crate::stand_in::stand_in;

async fn mention_in(space: &str, selector: &str) -> Result<Mention> {
    let caller = Caller::of_space(SpaceId::from(space.to_owned()));
    let written = references(&format!("[[{selector}]]")).unwrap().remove(0);
    super::mention(&stand_in(), &caller, None, written).await
}

async fn mention_by_user_in(directory: &str, selector: &str) -> Result<Mention> {
    let written = references(&format!("[[{selector}]]")).unwrap().remove(0);
    super::mention(
        &stand_in(),
        Caller::root(),
        Some(Path::new(directory)),
        written,
    )
    .await
}

#[tokio::test]
async fn the_users_reference_resolves_in_the_workspace_of_their_directory() {
    let pr = mention_by_user_in("/work/three/src", "pr42").await.unwrap();
    assert_eq!(pr.selector.to_string(), "r12/pr42");
    let space = mention_by_user_in("/work/three/src", "s.").await.unwrap();
    assert_eq!(space.selector.to_string(), "s3", "{space:?}");
}

#[tokio::test]
async fn one_entity_keeps_its_whole_selector_name_state_and_url() {
    let mention = mention_in("three", "pr42").await.unwrap();
    assert_eq!(mention.written, "pr42");
    assert_eq!(mention.selector.to_string(), "r12/pr42");
    let [pr] = &mention.entities[..] else {
        panic!("{mention:?}");
    };
    assert_eq!(pr.selector.to_string(), "r12/pr42");
    assert_eq!(pr.state.as_deref(), Some("open"));
    assert!(
        pr.url
            .as_deref()
            .is_some_and(|url| url.ends_with("/pulls/42")),
        "{pr:?}"
    );
}

#[tokio::test]
async fn a_thread_keeps_the_number_each_space_gives_it() {
    let mention = mention_in("three", "t8").await.unwrap();
    let [thread] = &mention.entities[..] else {
        panic!("{mention:?}");
    };
    let numbers: Vec<String> = thread.numbers.iter().map(ToString::to_string).collect();
    assert_eq!(numbers, ["s6/t1", "s3/t8"]);
    assert_eq!(thread.state.as_deref(), Some("open"));
}

#[tokio::test]
async fn a_set_keeps_its_members_of_the_moment() {
    let mention = mention_in("three", "s3/s").await.unwrap();
    let mut members: Vec<String> = (mention.entities.iter())
        .map(|entity| entity.selector.to_string())
        .collect();
    members.sort();
    assert_eq!(members, ["s5", "s6"]);
    assert_eq!(mention.total, 2);
    assert_eq!(mention.selector.to_string(), "s3/s");
}

#[tokio::test]
async fn the_current_space_is_the_writers() {
    let mention = mention_in("six", "s.").await.unwrap();
    assert_eq!(mention.selector.to_string(), "s6");
    assert_eq!(mention.entities[0].name.as_deref(), Some("six"));
}

#[tokio::test]
async fn one_item_its_forge_does_not_have_is_refused() {
    let refused = mention_in("three", "pr999").await.unwrap_err();
    assert!(refused.to_string().contains("r12/pr999"), "{refused:#}");
}

#[tokio::test]
async fn a_post_or_review_of_an_item_its_forge_does_not_have_is_refused() {
    for selector in ["pr999/post1", "pr999/review1"] {
        let refused = mention_in("three", selector).await.unwrap_err();
        assert!(refused.to_string().contains("r12/pr999"), "{refused:#}");
    }
}

#[tokio::test]
async fn one_entity_that_names_none_is_refused() {
    let refused = mention_in("three", "s40").await.unwrap_err();
    assert!(refused.to_string().contains("s40"), "{refused:#}");
}

#[tokio::test]
async fn a_post_or_review_of_a_pr_keeps_its_kind_and_the_prs_url() {
    for (selector, kind) in [("pr42/post2", Kind::Post), ("pr42/review1", Kind::Review)] {
        let mention = mention_in("three", selector).await.unwrap();
        let [entity] = &mention.entities[..] else {
            panic!("{mention:?}");
        };
        assert_eq!((entity.kind, entity.state.as_deref()), (kind, None));
        assert!(
            (entity.url.as_deref()).is_some_and(|url| url.ends_with("/pulls/42")),
            "{entity:?}"
        );
    }
}
