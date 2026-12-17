use std::future::pending;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use anyhow::bail;

use super::take;

#[tokio::test(start_paused = true)]
async fn a_held_turn_is_reported_and_waited_for() {
    let git_dir = tempfile::tempdir().unwrap();
    let free = async { bail!("a free turn was reported as held") };
    let earlier = take(git_dir.path(), free, pending()).await.unwrap();
    assert!(earlier.is_some(), "a free turn is taken at once");
    let reported = Arc::new(AtomicBool::new(false));
    let waiting = tokio::spawn({
        let git_dir = git_dir.path().to_owned();
        let reported = reported.clone();
        async move {
            let held = async {
                reported.store(true, Ordering::Relaxed);
                Ok(())
            };
            take(&git_dir, held, pending()).await
        }
    });
    tokio::time::sleep(Duration::from_secs(3600)).await;
    let reported = reported.load(Ordering::Relaxed);
    assert!(reported, "the wait was not reported");
    assert!(!waiting.is_finished(), "the turn was taken while held");
    drop(earlier);
    let taken = waiting.await.unwrap().unwrap();
    assert!(taken.is_some(), "{taken:?}");
}

#[tokio::test(start_paused = true)]
async fn a_stop_ends_the_wait_for_a_held_turn() {
    let git_dir = tempfile::tempdir().unwrap();
    let quiet = || async { Ok(()) };
    let _earlier = take(git_dir.path(), quiet(), pending()).await.unwrap();
    let stopped = take(git_dir.path(), quiet(), async {}).await.unwrap();
    assert!(stopped.is_none(), "{stopped:?}");
}
