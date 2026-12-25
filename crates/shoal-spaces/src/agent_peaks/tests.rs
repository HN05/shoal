use super::*;

const GIB: u64 = 1 << 30;

fn space() -> SpaceId {
    "api".into()
}

#[test]
fn a_rise_of_a_build_s_worth_during_a_call_is_told_once_an_hour() {
    let mut peaks = AgentPeaks::default();
    let start = Instant::now();
    peaks.observe([(space(), Some(GIB))]);
    assert_eq!(peaks.rise_after_call(&space(), start), None);
    peaks.observe([(space(), Some(5 * GIB))]);
    peaks.observe([(space(), Some(2 * GIB))]);
    assert_eq!(peaks.rise_after_call(&space(), start), Some(4 * GIB));
    peaks.observe([(space(), Some(6 * GIB))]);
    assert_eq!(peaks.rise_after_call(&space(), start), None);
    peaks.observe([(space(), Some(9 * GIB))]);
    let later = start + NUDGE_INTERVAL;
    assert_eq!(peaks.rise_after_call(&space(), later), Some(3 * GIB));
    peaks.observe([(space(), Some(10 * GIB))]);
    let much_later = later + NUDGE_INTERVAL;
    assert_eq!(peaks.rise_after_call(&space(), much_later), None);
}

#[test]
fn a_missed_reading_keeps_the_baseline_and_the_peak() {
    let mut peaks = AgentPeaks::default();
    let start = Instant::now();
    peaks.observe([(space(), Some(GIB))]);
    assert_eq!(peaks.rise_after_call(&space(), start), None);
    peaks.observe([(space(), Some(5 * GIB))]);
    peaks.observe([(space(), None)]);
    peaks.observe([(space(), Some(2 * GIB))]);
    assert_eq!(peaks.rise_after_call(&space(), start), Some(4 * GIB));
}

#[test]
fn a_missed_reading_keeps_the_hourly_limit() {
    let mut peaks = AgentPeaks::default();
    let start = Instant::now();
    peaks.observe([(space(), Some(GIB))]);
    peaks.rise_after_call(&space(), start);
    peaks.observe([(space(), Some(5 * GIB))]);
    assert_eq!(peaks.rise_after_call(&space(), start), Some(4 * GIB));
    peaks.observe([(space(), None)]);
    peaks.observe([(space(), Some(9 * GIB))]);
    assert_eq!(peaks.rise_after_call(&space(), start), None);
    peaks.observe([(space(), Some(13 * GIB))]);
    assert_eq!(peaks.rise_after_call(&space(), start), None);
    peaks.observe([(space(), Some(17 * GIB))]);
    let later = start + NUDGE_INTERVAL;
    assert_eq!(peaks.rise_after_call(&space(), later), Some(4 * GIB));
}

#[test]
fn a_call_that_ends_on_a_missed_reading_leaves_the_next_no_baseline() {
    let mut peaks = AgentPeaks::default();
    let start = Instant::now();
    peaks.observe([(space(), Some(GIB))]);
    peaks.rise_after_call(&space(), start);
    peaks.observe([(space(), None)]);
    assert_eq!(peaks.rise_after_call(&space(), start), None);
    peaks.observe([(space(), Some(5 * GIB))]);
    assert_eq!(peaks.rise_after_call(&space(), start), None);
    peaks.observe([(space(), Some(9 * GIB))]);
    assert_eq!(peaks.rise_after_call(&space(), start), Some(4 * GIB));
}

#[test]
fn a_space_never_read_has_no_baseline() {
    let mut peaks = AgentPeaks::default();
    let start = Instant::now();
    peaks.observe([(space(), None)]);
    assert_eq!(peaks.rise_after_call(&space(), start), None);
    peaks.observe([(space(), Some(5 * GIB))]);
    assert_eq!(peaks.rise_after_call(&space(), start), None);
}

#[test]
fn a_space_that_is_gone_is_forgotten() {
    let mut peaks = AgentPeaks::default();
    let start = Instant::now();
    peaks.observe([(space(), Some(GIB))]);
    peaks.rise_after_call(&space(), start);
    peaks.observe([]);
    peaks.observe([(space(), Some(5 * GIB))]);
    assert_eq!(peaks.rise_after_call(&space(), start), None);
}
