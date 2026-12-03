use super::*;

#[test]
fn the_lid_is_docked_only_where_closing_it_does_not_sleep_and_none_without_one() {
    let lid = |closed, docked| Some(Lid { closed, docked });
    assert_eq!(super::lid(Some(false), Some(true)), lid(false, false));
    assert_eq!(super::lid(Some(true), Some(true)), lid(true, false));
    assert_eq!(super::lid(Some(true), Some(false)), lid(true, true));
    assert_eq!(super::lid(Some(true), None), lid(true, false));
    assert_eq!(super::lid(None, Some(false)), None);
}

#[test]
fn the_idle_time_reads_nanoseconds_and_refuses_a_negative_count() {
    assert_eq!(idle_time(125_000_000_000), Some(Duration::from_secs(125)));
    assert_eq!(idle_time(-1), None);
}

#[test]
fn the_sleep_timer_reads_minutes_and_is_none_when_it_never_sleeps() {
    assert_eq!(sleep_timer(Some(15)), Some(Duration::from_secs(15 * 60)));
    assert_eq!(sleep_timer(Some(0)), None);
    assert_eq!(sleep_timer(Some(-1)), None);
    assert_eq!(sleep_timer(None), None);
}

#[test]
fn a_timer_reading_serves_until_it_is_five_minutes_old_whatever_it_read() {
    let read_at = Instant::now();
    for timer in [Some(Duration::from_secs(15 * 60)), None] {
        let reading = TimerReading { timer, read_at };
        assert!(reading.fresh_at(read_at));
        assert!(reading.fresh_at(read_at + Duration::from_secs(5 * 60 - 1)));
        assert!(!reading.fresh_at(read_at + Duration::from_secs(5 * 60)));
    }
}
