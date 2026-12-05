use super::*;

fn aged(age_millis: u64) -> SharedRead {
    SharedRead {
        url: "https://forge.example/o/r/pulls/1".to_owned(),
        version: "1.0.0".to_owned(),
        age_millis,
        outcome: ReadOutcome::Failed,
    }
}

#[test]
fn a_read_began_its_age_before_it_arrived_rounded_earlier() {
    let received = UnixTime::from_seconds(1_000);
    assert_eq!(aged(0).began(received), received);
    assert_eq!(aged(2_000).began(received), UnixTime::from_seconds(998));
    assert_eq!(aged(2_001).began(received), UnixTime::from_seconds(997));
}

#[test]
fn a_read_the_hub_held_ages_by_the_time_it_held_it() {
    let held = aged(1_500).held(Duration::from_millis(2_250));
    assert_eq!(held.age_millis, 3_750);
}
