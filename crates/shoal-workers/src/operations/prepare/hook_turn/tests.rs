use std::future::pending;
use std::time::Duration;

use super::take;

#[tokio::test(start_paused = true)]
async fn a_hooks_turn_waits_for_the_worker_that_holds_it() {
    let git_dir = tempfile::tempdir().unwrap();
    let earlier = take(git_dir.path(), pending()).await.unwrap();
    assert!(earlier.is_some(), "a free turn is taken at once");
    let waiting = tokio::spawn({
        let git_dir = git_dir.path().to_owned();
        async move { take(&git_dir, pending()).await }
    });
    tokio::time::sleep(Duration::from_secs(3600)).await;
    assert!(!waiting.is_finished(), "the turn was taken while held");
    drop(earlier);
    let taken = waiting.await.unwrap().unwrap();
    assert!(taken.is_some(), "{taken:?}");
}

#[tokio::test(start_paused = true)]
async fn a_stop_ends_the_wait_for_a_held_turn() {
    let git_dir = tempfile::tempdir().unwrap();
    let _earlier = take(git_dir.path(), pending()).await.unwrap();
    let stopped = take(git_dir.path(), async {}).await.unwrap();
    assert!(stopped.is_none(), "{stopped:?}");
}
