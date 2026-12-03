use super::*;
use futures_util::FutureExt;

#[tokio::test]
async fn turns_on_one_key_wait_for_each_other_and_leave_no_lock_behind() {
    let turns = Turns::default();
    let key = "https://gitlab.example/g/r/-/merge_requests/1";
    let first = turns.take(key.into()).await;
    let mut second = Box::pin(turns.take(key.into()));
    assert!((&mut second).now_or_never().is_none());
    // A turn on another key does not wait.
    let other = turns.take(format!("{key}0")).now_or_never();
    assert!(other.is_some());
    drop(other);
    drop(first);
    let second = second.await;
    drop(second);
    assert!(turns.locks().is_empty());
}

#[tokio::test]
async fn clones_share_the_turns() {
    let turns = Turns::default();
    let key = "https://gitlab.example/g/r/-/merge_requests/1";
    let _first = turns.take(key.into()).await;
    assert!(turns.clone().take(key.into()).now_or_never().is_none());
}
