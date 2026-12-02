use std::collections::HashMap;

use shoal_daemon_base::signals::Wake;

use super::move_open;
use crate::follow_ups::FollowUps;
use crate::threads::tests::{caller, open, send, tree};

#[tokio::test]
async fn moving_a_space_s_threads_tells_the_side_that_stays() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let child = caller(&tree.child);
    let thread = open(fixture, &child, None).await;
    send(fixture, &child, &thread, "Which port?").await;
    let (from, to) = (tree.child.id.clone(), tree.sibling.id.clone());
    let records = fixture.daemon.clone();
    let (moved, follow_ups) = (fixture.store())
        .write(move |tx| move_open(tx, &*records, &from, &to, &HashMap::new()))
        .await
        .unwrap();
    assert_eq!(moved.len(), 1);
    let told = FollowUps::wake(Wake::Threads).and(FollowUps::wake(Wake::Messages));
    assert_eq!(follow_ups, told);
}
