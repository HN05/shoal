use shoal_daemon_base::signals::Wake;
use shoal_protocol::threads::{Outcome, Resolution, Sender, Side};

use crate::follow_ups::FollowUps;
use crate::threads::tests::{caller, open, send, tree};

#[tokio::test]
async fn a_resolution_tells_the_other_side_and_reopening_an_open_thread_changes_nothing() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let child = caller(&tree.child);
    let thread = open(fixture, &child, None).await;
    let thread = send(fixture, &child, &thread, "Which port?").await;
    let coordination = &fixture.coordination;
    let reopened = coordination.record_resolution(&thread, Side::Opener, None, "child".into());
    assert_eq!(reopened.await.unwrap().1, FollowUps::default());
    let answered = Resolution {
        outcome: Outcome::Answered,
        by: Sender::Space,
        by_space: Some(tree.child.id.clone()),
        resolved_at: crate::time::UnixTime::now(),
    };
    let resolved =
        coordination.record_resolution(&thread, Side::Opener, Some(answered), "child".into());
    let told = FollowUps::wake(Wake::Threads).and(FollowUps::wake(Wake::Messages));
    assert_eq!(resolved.await.unwrap().1, told);
}
