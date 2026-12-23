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
