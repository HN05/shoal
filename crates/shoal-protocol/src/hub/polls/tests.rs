use super::*;

fn aged(age_millis: u64) -> SharedRead {
    SharedRead {
        id: ReadId::from_u128(1),
        url: "https://forge.example/o/r/pulls/1".to_owned(),
        version: "1.0.0".to_owned(),
        age_millis,
        outcome: ReadOutcome::Failed {
            errors: BTreeMap::new(),
        },
    }
}

#[test]
fn a_read_began_its_age_and_the_links_transit_before_it_arrived_rounded_earlier() {
    let received = UnixTime::from_seconds(1_000);
    let sent = received - LINK_TRANSIT;
    assert_eq!(aged(0).began(received), sent);
    assert_eq!(aged(2_000).began(received), sent - Duration::from_secs(2));
    assert_eq!(aged(2_001).began(received), sent - Duration::from_secs(3));
}

#[test]
fn news_the_hub_held_ages_its_read_and_leaves_a_roster_alone() {
    let news = PollNews::Read {
        machine: MemberId::from("a".to_owned()),
        read: aged(500),
    };
    let PollNews::Read { read, .. } = news.held(Duration::from_millis(250)) else {
        panic!("a read stays a read");
    };
    assert_eq!(read.age_millis, 750);
    let roster = PollNews::Roster(Vec::new());
    assert_eq!(roster.clone().held(Duration::from_secs(1)), roster);
}

#[test]
fn a_read_the_hub_held_ages_by_the_time_it_held_it() {
    let held = aged(1_500).held(Duration::from_millis(2_250));
    assert_eq!(held.age_millis, 3_750);
}
