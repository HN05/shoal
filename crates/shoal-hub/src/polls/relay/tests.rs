use shoal_protocol::forge::items::link::LinkKind;
use shoal_protocol::hub::polls::{Follow, ReadOutcome};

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
        age_millis: 0,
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

/// The news `machine` takes as it starts to follow, written now.
fn first_news(relay: &Relay, machine_name: &str) -> Vec<PollNews> {
    let first = relay.follow(&machine(machine_name)).first;
    first.into_iter().map(Relayed::written).collect()
}

#[test]
fn a_read_reaches_the_items_followers_and_its_forges_pollers_but_not_its_reader() {
    let relay = Relay::default();
    relay.report(machine("a"), follows(&[PR], &[]));
    relay.report(machine("b"), follows(&[], &["forge.example"]));
    relay.report(machine("c"), follows(&[], &["other.example"]));
    relay.report(machine("d"), follows(&[], &["forge.example"]));
    let mut news = BTreeMap::new();
    for name in ["a", "b", "c", "d"] {
        news.insert(name, relay.follow(&machine(name)).news);
    }
    relay.share(machine("b"), read(PR, whole()));
    let elsewhere = "https://forge.example/o/r/pulls/9";
    relay.share(machine("b"), read(elsewhere, whole()));

    let expected = vec![("b".to_owned(), PR.to_owned())];
    let mut taken = |name: &str| reads_taken(&relay, &machine(name), news.get_mut(name).unwrap());
    assert_eq!(taken("a"), expected, "a follows the item");
    assert_eq!(taken("b"), vec![], "b read it");
    assert_eq!(taken("c"), vec![], "c polls another forge");
    assert_eq!(taken("d"), expected, "d polls its forge");
}

#[test]
fn a_machine_that_starts_following_takes_the_latest_whole_reads_of_its_items() {
    let relay = Relay::default();
    relay.report(machine("a"), follows(&[PR], &["forge.example"]));
    relay.share(machine("a"), read(PR, whole()));
    relay.share(
        machine("a"),
        read(
            PR,
            ReadOutcome::Failed {
                errors: Default::default(),
            },
        ),
    );

    relay.report(machine("b"), follows(&[], &[]));
    let first = first_news(&relay, "b");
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
    let first = first_news(&relay, "a");
    assert!(matches!(first.as_slice(), [PollNews::Roster(roster)] if roster.is_empty()));
    relay.report(machine("a"), follows(&[PR], &[]));
    let first = first_news(&relay, "a");
    assert_eq!(first.len(), 1, "{first:?}");
}

#[tokio::test(start_paused = true)]
async fn a_latest_read_passed_on_later_is_aged_by_the_time_the_hub_kept_it() {
    let relay = Relay::default();
    relay.report(machine("a"), follows(&[PR], &["forge.example"]));
    relay.share(machine("a"), read(PR, whole()));
    tokio::time::advance(std::time::Duration::from_secs(20)).await;

    relay.report(machine("b"), follows(&[PR], &[]));
    let ages: Vec<u64> = first_news(&relay, "b")
        .into_iter()
        .filter_map(|news| match news {
            PollNews::Read { read, .. } => Some(read.age_millis),
            PollNews::Roster(_) => None,
        })
        .collect();
    assert_eq!(ages, vec![20_000]);
}

#[tokio::test(start_paused = true)]
async fn the_hub_keeps_the_read_that_began_last_whatever_order_they_came_in() {
    let relay = Relay::default();
    relay.report(machine("a"), follows(&[PR], &["forge.example"]));
    relay.share(machine("b"), read(PR, whole()));
    let crossed = SharedRead {
        age_millis: 5_000,
        ..read(PR, whole())
    };
    relay.share(machine("c"), crossed);

    relay.report(machine("d"), follows(&[PR], &[]));
    let readers: Vec<String> = first_news(&relay, "d")
        .into_iter()
        .filter_map(|news| match news {
            PollNews::Read { machine, .. } => Some(machine.to_string()),
            PollNews::Roster(_) => None,
        })
        .collect();
    assert_eq!(readers, vec!["b".to_owned()]);
}

#[tokio::test(start_paused = true)]
async fn a_read_waiting_for_its_follower_ages_until_it_is_written() {
    let relay = Relay::default();
    relay.report(machine("a"), follows(&[PR], &[]));
    let mut news = relay.follow(&machine("a")).news;
    relay.share(machine("b"), read(PR, whole()));
    tokio::time::advance(std::time::Duration::from_secs(3)).await;
    let taken = std::iter::from_fn(|| news.try_recv().ok()).find_map(|relayed| {
        match relay.taken(&machine("a"), relayed) {
            Some(PollNews::Read { read, .. }) => Some(read.age_millis),
            _ => None,
        }
    });
    assert_eq!(taken, Some(3_000));
}

#[test]
fn an_announcement_that_changes_nothing_of_its_reads_resends_none() {
    let relay = Relay::default();
    relay.report(machine("a"), follows(&[PR], &["forge.example"]));
    relay.share(machine("b"), read(PR, whole()));
    let mut news = relay.follow(&machine("c")).news;
    relay.report(
        machine("a"),
        follows(
            &[PR, "https://forge.example/o/r/pulls/2"],
            &["forge.example"],
        ),
    );
    assert_eq!(reads_taken(&relay, &machine("a"), &mut news), vec![]);
}

#[tokio::test(start_paused = true)]
async fn a_kept_read_ages_until_it_is_written_behind_the_ones_before_it() {
    let relay = Relay::default();
    relay.report(machine("a"), follows(&[PR], &["forge.example"]));
    relay.share(machine("a"), read(PR, whole()));
    relay.report(machine("b"), follows(&[PR], &[]));
    let first = relay.follow(&machine("b")).first;
    tokio::time::advance(std::time::Duration::from_secs(4)).await;
    let ages: Vec<u64> = (first.into_iter().map(Relayed::written))
        .filter_map(|news| match news {
            PollNews::Read { read, .. } => Some(read.age_millis),
            PollNews::Roster(_) => None,
        })
        .collect();
    assert_eq!(ages, vec![4_000]);
}

#[test]
fn an_announcement_that_comes_after_its_link_closed_is_dropped() {
    let relay = Relay::default();
    relay.report(machine("a"), follows(&[PR], &[]));
    relay.report_while(machine("b"), follows(&[], &["forge.example"]), || false);
    let roster = first_news(&relay, "a");
    assert!(
        matches!(roster.as_slice(), [PollNews::Roster(roster)] if roster.len() == 1),
        "{roster:?}"
    );
}

#[test]
fn a_teardown_keeps_what_a_link_that_opened_meanwhile_announced() {
    let relay = Relay::default();
    relay.report(machine("a"), follows(&[PR], &[]));
    relay.report(machine("b"), follows(&[], &["forge.example"]));
    relay.leave_while(&machine("b"), || false);
    let roster = first_news(&relay, "a");
    assert!(
        matches!(roster.as_slice(), [PollNews::Roster(roster)] if roster.len() == 2),
        "{roster:?}"
    );
}
