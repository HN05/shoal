use shoal_daemon_base::signals::Wake;
use shoal_protocol::threads::{Sender, Side, ThreadSpace};

use super::record_replies;
use crate::follow_ups::FollowUps;
use crate::threads::{
    posting::{Attached, Poster, record_post},
    tests::{caller, open, post, tree},
};

#[tokio::test]
async fn the_user_s_reply_in_a_chat_changes_the_thread_it_answers_and_only_that() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let (id, records) = (tree.child.id.clone(), fixture.daemon.clone());
    let replied = (fixture.store())
        .write(move |tx| record_replies(tx, &*records, &id, Some("8080")))
        .await
        .unwrap();
    assert_eq!(replied, FollowUps::default());

    let thread = open(fixture, &caller(&tree.child), None).await;
    let poster = Poster {
        side: Some(Side::Opener),
        sender: Sender::Space,
        space: Some(ThreadSpace::here(tree.child.id.clone())),
        seen: thread.holder.clone(),
    };
    let (id, records) = (tree.child.id.clone(), fixture.daemon.clone());
    let replied = (fixture.store())
        .write(move |tx| {
            let asked = post("Which port?");
            let attached = Attached::default();
            let _posted = record_post(tx, thread.id, &poster, &asked, attached, true, &*records)?;
            record_replies(tx, &*records, &id, Some("8080"))
        })
        .await
        .unwrap();
    // The reply takes back the unread alert of the post it answers.
    assert_eq!(replied, FollowUps::wake(Wake::Threads));
}
