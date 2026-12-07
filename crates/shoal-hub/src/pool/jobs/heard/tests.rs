use super::*;

fn at(seconds: i64) -> UnixTime {
    UnixTime::from_seconds(seconds)
}

#[test]
fn a_poll_takes_the_latest_hub_time_heard_before_it_began() {
    let mut heard = HeardTimes::default();
    assert_eq!(heard.before(at(10)), None);
    heard.heard(at(5), at(105));
    heard.heard(at(8), at(108));
    heard.heard(at(10), at(110));
    assert_eq!(heard.before(at(10)), Some(at(108)));
    assert_eq!(heard.before(at(11)), Some(at(110)));
}

#[test]
fn a_machine_keeps_only_its_latest_replies() {
    let mut heard = HeardTimes::default();
    for second in 0..=(KEPT as i64) {
        heard.heard(at(second), at(100 + second));
    }
    assert_eq!(heard.before(at(1)), None);
    assert_eq!(heard.before(at(2)), Some(at(101)));
}
