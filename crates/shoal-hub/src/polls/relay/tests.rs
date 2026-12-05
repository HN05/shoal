use shoal_protocol::forge::items::link::LinkKind;
use shoal_protocol::{
    hub::polls::{Follow, ReadOutcome},
    time::UnixTime,
};

use super::*;

const PR: &str = "https://forge.example/o/r/pulls/1";

fn machine(name: &str) -> MemberId {
    MemberId::from(name.to_owned())
}

fn follows(urls: &[&str], hosts: &[&str]) -> PollsReport {
    PollsReport {
        follows: (urls.iter())
            .map(|url| Follow {
                url: (*url).to_owned(),
                kind: LinkKind::Pr,
                host: "forge.example".to_owned(),
                interval_seconds: 30,
            })
            .collect(),
        hosts: hosts.iter().map(|host| (*host).to_owned()).collect(),
    }
}

fn read(url: &str, outcome: ReadOutcome) -> SharedRead {
    SharedRead {
        url: url.to_owned(),
        version: "1".to_owned(),
        read_at: UnixTime::from_seconds(1_800_000_000),
        outcome,
    }
}

fn whole() -> ReadOutcome {
    ReadOutcome::Read {
        snapshot: serde_json::json!({}),
        state: None,
    }
}

/// The reads `machine` takes of what the relay sent since `news` began.
fn reads_taken(
    relay: &Relay,
    machine: &MemberId,
    news: &mut broadcast::Receiver<Relayed>,
) -> Vec<(String, String)> {
    let mut taken = Vec::new();
    while let Ok(relayed) = news.try_recv() {
        if let Some(PollNews::Read { machine: by, read }) = relay.taken(machine, relayed) {
            taken.push((by.to_string(), read.url));
        }
    }
    taken
}

#[test]
fn a_read_reaches_the_items_followers_and_its_forges_pollers_but_not_its_reader() {
    let relay = Relay::default();
    relay.report(machine("a"), follows(&[PR], &[]));
    relay.report(machine("b"), follows(&[], &["forge.example"]));
    relay.report(machine("c"), follows(&[], &["other.example"]));
    let mut news = relay.follow(&machine("a")).news;
    relay.share(machine("b"), read(PR, whole()));
    let elsewhere = "https://forge.example/o/r/pulls/9";
    relay.share(machine("b"), read(elsewhere, whole()));

    let expected = vec![("b".to_owned(), PR.to_owned())];
    let mut a = news.resubscribe();
    let mut b = news.resubscribe();
    assert_eq!(reads_taken(&relay, &machine("a"), &mut news), expected);
    assert_eq!(reads_taken(&relay, &machine("b"), &mut b), vec![]);
    assert_eq!(reads_taken(&relay, &machine("c"), &mut a), vec![]);
}

#[test]
fn a_machine_that_starts_following_takes_the_latest_whole_reads_of_its_items() {
    let relay = Relay::default();
    relay.report(machine("a"), follows(&[PR], &["forge.example"]));
    relay.share(machine("a"), read(PR, whole()));
    relay.share(machine("a"), read(PR, ReadOutcome::Failed));

    relay.report(machine("b"), follows(&[], &[]));
    let first = relay.follow(&machine("b")).first;
    assert!(matches!(first.as_slice(), [PollNews::Roster(roster)] if roster.len() == 2));

    let mut news = relay.follow(&machine("b")).news;
    relay.report(machine("b"), follows(&[PR], &[]));
    let taken = reads_taken(&relay, &machine("b"), &mut news);
    assert_eq!(taken, vec![("a".to_owned(), PR.to_owned())]);
    let mut news = relay.follow(&machine("c")).news;
    relay.report(machine("b"), follows(&[PR], &["forge.example"]));
    assert_eq!(reads_taken(&relay, &machine("a"), &mut news), vec![]);
}

#[test]
fn a_machine_that_leaves_takes_its_items_latest_reads_with_it() {
    let relay = Relay::default();
    relay.report(machine("a"), follows(&[PR], &["forge.example"]));
    relay.share(machine("a"), read(PR, whole()));
    relay.leave(&machine("a"));
    let first = relay.follow(&machine("a")).first;
    assert!(matches!(first.as_slice(), [PollNews::Roster(roster)] if roster.is_empty()));
    relay.report(machine("a"), follows(&[PR], &[]));
    let first = relay.follow(&machine("a")).first;
    assert_eq!(first.len(), 1, "{first:?}");
}
