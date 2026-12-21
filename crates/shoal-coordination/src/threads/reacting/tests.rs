use super::with_reaction;
use crate::scope::Caller;
use crate::threads::stored::{StoredParty, StoredReaction};
use crate::threads::tests::{caller, full, open, send, tree};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceName;
use shoal_protocol::threads::{Holder, ReactionName};

fn given(reaction: ReactionName, by: &str, name: Option<&str>) -> StoredReaction {
    StoredReaction {
        reaction,
        by: StoredParty {
            id: SpaceId::from(by),
            name: name.map(|name| SpaceName::from(name.to_owned())),
            number: None,
        },
    }
}

#[test]
fn a_party_gives_each_reaction_once_and_takes_back_only_its_own() {
    let fix_heart = given(ReactionName::Heart, "fix", None);
    let renamed = given(ReactionName::Heart, "fix", Some("renamed"));
    let api_heart = given(ReactionName::Heart, "api", None);
    let fix_eyes = given(ReactionName::Eyes, "fix", None);
    let current = [fix_heart.clone(), api_heart.clone()];
    let changes = [
        with_reaction(&current, fix_eyes.clone(), false),
        with_reaction(&current, renamed.clone(), false),
        with_reaction(&current, renamed, true),
        with_reaction(&current, fix_eyes, true),
    ];
    let expected = [
        Some(vec![
            fix_heart,
            api_heart.clone(),
            given(ReactionName::Eyes, "fix", None),
        ]),
        None,
        Some(vec![api_heart]),
        None,
    ];
    assert_eq!(changes, expected);
}

#[tokio::test]
async fn each_party_reacts_to_a_post_and_removes_its_reaction() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let (parent, child) = (caller(&tree.parent), caller(&tree.child));
    let thread = open(fixture, &parent, Some(&tree.child)).await;
    send(fixture, &parent, &thread, "Use 8080").await;
    let react = |by, post, reaction, remove| {
        (fixture.coordination).react_to_post(&**fixture, by, full(&thread), post, reaction, remove)
    };
    react(&parent, 1, ReactionName::PlusOne, false)
        .await
        .unwrap();
    react(&child, 1, ReactionName::PlusOne, false)
        .await
        .unwrap();
    react(&child, 1, ReactionName::Eyes, false).await.unwrap();
    let reacted = react(&child, 1, ReactionName::PlusOne, true).await.unwrap();
    let given: Vec<_> = (reacted.posts[0].reactions.iter())
        .map(|given| {
            (
                given.reaction,
                given.by.space().map(|space| space.id.clone()),
            )
        })
        .collect();
    let expected = [
        (ReactionName::PlusOne, Some(tree.parent.id.clone())),
        (ReactionName::Eyes, Some(tree.child.id.clone())),
    ];
    assert_eq!(given, expected);
    let missing = react(&parent, 9, ReactionName::Heart, false)
        .await
        .unwrap_err();
    assert!(
        missing.to_string().contains("post9 does not exist"),
        "{missing}"
    );
}

#[tokio::test]
async fn the_user_reacts_as_the_user_and_a_reader_reacts_to_nothing() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let thread = open(fixture, Caller::root(), Some(&tree.parent)).await;
    send(fixture, Caller::root(), &thread, "Use 8080").await;
    let react = |by| {
        (fixture.coordination).react_to_post(
            &**fixture,
            by,
            full(&thread),
            1,
            ReactionName::Rocket,
            false,
        )
    };
    let reacted = react(Caller::root()).await.unwrap();
    assert_eq!(reacted.posts[0].reactions[0].by, Holder::User);
    let refused = format!("{:#}", react(&caller(&tree.beside)).await.unwrap_err());
    assert!(refused.contains("take no part"), "{refused}");
}
