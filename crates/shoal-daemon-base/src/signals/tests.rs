use super::{Signals, Wake, Wakes};

#[tokio::test]
async fn wake_wakes_only_the_waits_it_names() {
    let signals = Signals::default();
    let messages = signals.watch_messages();
    let threads = signals.watch_threads();

    signals.wake(Wakes::from(Wake::Messages) | Wake::Cleanup);

    assert!(messages.has_changed().unwrap());
    assert!(!threads.has_changed().unwrap());
    // `notify_one` keeps a permit, so a wait that starts afterwards returns.
    signals.cleanup_woken().await;
}

#[test]
fn wakes_hold_what_they_were_built_from() {
    let wakes = Wakes::default() | Wake::Threads | Wake::LostReports;

    let held: Vec<_> = wakes.iter().collect();

    assert_eq!(held, [Wake::Threads, Wake::LostReports]);
    assert!(!wakes.contains(Wake::Cleanup), "{wakes:?}");
}
