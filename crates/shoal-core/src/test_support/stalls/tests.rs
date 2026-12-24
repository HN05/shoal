use super::*;

const SECOND: Duration = Duration::from_secs(1);

#[test]
fn rounds_within_the_tolerance_count_no_stall() {
    let start = Instant::now();
    let mut probes = Probes::new(start);
    probes.finish_round(start + PROBE_INTERVAL + PROBE_TOLERANCE);
    assert_eq!(
        probes.stalled_by(start + PROBE_INTERVAL + PROBE_TOLERANCE),
        Duration::ZERO
    );
}

#[test]
fn a_late_round_counts_its_lateness_as_stalled() {
    let start = Instant::now();
    let mut probes = Probes::new(start);
    probes.finish_round(start + 40 * SECOND);
    let lateness = 40 * SECOND - PROBE_INTERVAL - PROBE_TOLERANCE;
    assert_eq!(probes.stalled_by(start + 40 * SECOND), lateness);
}

#[test]
fn a_round_still_stalled_counts_before_it_finishes() {
    let start = Instant::now();
    let probes = Probes::new(start);
    let lateness = 40 * SECOND - PROBE_INTERVAL - PROBE_TOLERANCE;
    assert_eq!(probes.stalled_by(start + 40 * SECOND), lateness);
}

#[test]
fn a_guard_leaves_stalled_time_out() {
    assert_eq!(
        remaining(60 * SECOND, 90 * SECOND, 40 * SECOND),
        10 * SECOND
    );
    assert_eq!(
        remaining(60 * SECOND, 90 * SECOND, 20 * SECOND),
        Duration::ZERO
    );
}

#[tokio::test]
async fn within_returns_the_output_or_none_once_the_limit_passes() {
    assert_eq!(within(60 * SECOND, async { 7 }).await, Some(7));
    assert_eq!(
        within(Duration::from_millis(50), std::future::pending::<()>()).await,
        None
    );
}

#[tokio::test(start_paused = true)]
async fn a_paused_clock_runs_a_guard_out_as_it_runs_out_a_timeout() {
    let pending = within(60 * SECOND, std::future::pending::<()>());
    assert_eq!(pending.await, None);
}

#[tokio::test]
async fn a_guard_returns_the_output_of_what_it_awaits() {
    assert_eq!(guard("the answer", async { 7 }).await, 7);
}

#[tokio::test(start_paused = true)]
async fn a_hung_wait_names_what_it_awaited_and_where() {
    let line = line!() + 1;
    let hung = tokio::spawn(guard("the answer", std::future::pending::<()>()));
    let panic = hung.await.unwrap_err().into_panic();
    let message = panic.downcast_ref::<String>().unwrap();
    let expected = format!(
        "waited 60s for the answer while the machine kept up, at {}:{line}:",
        file!()
    );
    assert!(message.starts_with(&expected), "{message}");
}

#[test]
fn a_receive_returns_what_was_sent() {
    let (sender, receiver) = std::sync::mpsc::channel();
    sender.send(7).unwrap();
    assert_eq!(receive("the number", &receiver), 7);
}

#[test]
fn a_receive_names_what_it_awaited_once_its_sender_is_gone() {
    let (sender, receiver) = std::sync::mpsc::channel::<()>();
    drop(sender);
    let panic = std::panic::catch_unwind(|| receive("the number", &receiver)).unwrap_err();
    let message = panic.downcast_ref::<String>().unwrap();
    assert!(
        message.starts_with("the number never came: its sender is gone, at "),
        "{message}"
    );
}

#[tokio::test(start_paused = true)]
async fn a_receive_runs_out_while_tokio_s_clock_is_paused() {
    let (_sender, receiver) = std::sync::mpsc::channel::<()>();
    let limit = Duration::from_millis(10);
    let panic =
        std::panic::catch_unwind(|| receive_within(limit, "the number", &receiver)).unwrap_err();
    let message = panic.downcast_ref::<String>().unwrap();
    assert!(
        message.starts_with("waited 10ms for the number while the machine kept up, at "),
        "{message}"
    );
}

#[test]
fn a_wait_while_returns_once_its_condition_ends() {
    let state = std::sync::Arc::new((Mutex::new(false), Condvar::new()));
    let setter = std::sync::Arc::clone(&state);
    let set = thread::spawn(move || {
        *setter.0.lock().unwrap() = true;
        setter.1.notify_all();
    });
    let held = wait_while("the flag", &state.1, state.0.lock().unwrap(), |set| !*set);
    assert!(*held);
    drop(held);
    set.join().unwrap();
}

#[test]
fn together_holds_each_caller_until_all_arrive() {
    let meet = std::sync::Arc::new(together(2));
    let arrived = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let first = {
        let (meet, arrived) = (
            std::sync::Arc::clone(&meet),
            std::sync::Arc::clone(&arrived),
        );
        thread::spawn(move || {
            meet();
            arrived.load(std::sync::atomic::Ordering::SeqCst)
        })
    };
    arrived.store(true, std::sync::atomic::Ordering::SeqCst);
    meet();
    assert!(first.join().unwrap());
}
