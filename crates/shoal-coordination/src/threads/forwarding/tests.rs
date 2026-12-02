use shoal_daemon_base::signals::Wake;
use shoal_protocol::threads::{Sender, Side, ThreadSpace};

use super::{Forward, Successor};
use crate::follow_ups::FollowUps;
use crate::threads::{
    posting::Poster,
    rechecks::Seen,
    tests::{caller, open, send, tree},
};

#[tokio::test]
async fn a_forward_tells_the_new_holder() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let child = caller(&tree.child);
    let thread = open(fixture, &child, None).await;
    let thread = send(fixture, &child, &thread, "Which port?").await;
    let forward = Forward {
        poster: Poster {
            side: Some(Side::Holder),
            sender: Sender::Space,
            space: Some(ThreadSpace::here(tree.parent.id.clone())),
            seen: thread.holder.clone(),
        },
        side: Side::Holder,
        successor: Successor {
            party: Some(ThreadSpace::here(tree.sibling.id.clone())),
            numbered_in: None,
        },
        note: String::new(),
        unlink: false,
        seen: Seen::of(&thread),
    };
    let (id, records) = (thread.id, fixture.daemon.clone());
    let (_, follow_ups) = (fixture.store())
        .write(move |tx| forward.record(tx, id, &*records))
        .await
        .unwrap();
    let told = FollowUps::wake(Wake::Threads).and(FollowUps::wake(Wake::Messages));
    assert_eq!(follow_ups, told);
}
