use super::wrote;
use crate::scope::Caller;
use crate::threads::tests::{caller, full, open, post, send, tree};
use crate::time::UnixTime;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::references::WrittenIn::PlainText;
use shoal_protocol::threads::MAX_POST_LEN;
use shoal_protocol::threads::{NewPost, Post, Sender, ThreadSpace};

#[tokio::test]
async fn a_writer_amends_its_post_and_others_are_refused() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let thread = open(fixture, &caller(&tree.parent), Some(&tree.child)).await;
    let (parent, child) = (caller(&tree.parent), caller(&tree.child));
    send(fixture, &parent, &thread, "Use 8080").await;
    let amend = |by, post| {
        let text = "Use 8081".into();
        (fixture.coordination).amend_post(&**fixture, by, full(&thread), post, text, &PlainText)
    };
    let amended = amend(&parent, 1).await.unwrap();
    let first = &amended.posts[0];
    assert_eq!(first.post.text, "Use 8081");
    assert!(first.amended_at.is_some(), "{first:?}");
    let others = amend(&child, 1).await.unwrap_err().to_string();
    assert!(others.contains("only its writer amends a post"), "{others}");
    let missing = amend(&parent, 9).await.unwrap_err().to_string();
    assert!(missing.contains("post9 does not exist"), "{missing}");
}

#[tokio::test]
async fn an_amendment_that_would_outgrow_one_response_is_refused() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let thread = open(fixture, Caller::root(), Some(&tree.beside)).await;
    send(fixture, Caller::root(), &thread, "Use 8080").await;
    let long = "x".repeat(MAX_POST_LEN);
    loop {
        let posted = fixture.coordination.post_to_thread(
            &**fixture,
            Caller::root(),
            full(&thread),
            post(&long),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            &PlainText,
        );
        if posted.await.is_err() {
            break;
        }
    }
    let amend = (fixture.coordination).amend_post(
        &**fixture,
        Caller::root(),
        full(&thread),
        1,
        long,
        &PlainText,
    );
    let refused = amend.await.unwrap_err();
    assert!(format!("{refused:#}").contains("new thread"), "{refused:#}");
    let kept = (fixture.coordination).thread(&**fixture, Caller::root(), full(&thread));
    let first = &kept.await.unwrap().posts[0];
    assert!(first.amended_at.is_none(), "{first:?}");
}

fn post_by(sender: Sender, space: Option<&str>) -> Post {
    Post {
        id: 1,
        number: 1,
        created_at: UnixTime::from_seconds(1),
        amended_at: None,
        side: None,
        sender,
        space: space.map(|id| ThreadSpace {
            id: SpaceId::from(id),
            name: None,
            number: None,
        }),
        post: NewPost::default(),
        files: Vec::new(),
        references: Vec::new(),
        edits: Vec::new(),
        in_chat: false,
        forwarded_to: None,
        invited: Vec::new(),
        reactions: Vec::new(),
        alert: None,
    }
}

#[test]
fn only_the_party_that_wrote_a_post_wrote_it() {
    let (fix, user) = (SpaceId::from("fix"), SpaceId::root());
    let space = post_by(Sender::Space, Some("fix"));
    let users = post_by(Sender::User, None);
    let shoals = post_by(Sender::Shoal, None);
    let judged = [
        wrote(&space, &fix),
        wrote(&space, &user),
        wrote(&users, &user),
        wrote(&users, &fix),
        wrote(&shoals, &user),
        wrote(&shoals, &fix),
    ];
    assert_eq!(judged, [true, false, true, false, false, false]);
}
