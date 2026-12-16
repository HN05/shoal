use std::sync::atomic::AtomicBool;

use super::*;

#[tokio::test]
async fn a_subscription_that_starts_after_the_close_never_runs() {
    let subscriptions = Subscriptions::default();
    let spawned = AtomicBool::new(false);
    subscriptions.close().await;

    let id = subscriptions.register(|_| {
        spawned.store(true, Ordering::SeqCst);
        tokio::spawn(async {})
    });

    assert!(!spawned.load(Ordering::SeqCst));
    assert!(!subscriptions.stop(&id));
}

#[tokio::test]
async fn the_close_ends_a_running_subscription() {
    let subscriptions = Subscriptions::default();
    let (_never, pending) = oneshot::channel::<()>();
    let id = subscriptions.register(|_| {
        tokio::spawn(async move {
            let _ = pending.await;
        })
    });

    subscriptions.close().await;

    assert!(!subscriptions.stop(&id));
}
