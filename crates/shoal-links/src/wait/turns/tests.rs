use std::time::Duration;

use proptest::prelude::*;
use shoal_daemon_base::shared_polls::{Failure, ItemReads, ItemShare, Latest};
use shoal_ids::member_ids::MemberId;
use shoal_protocol::{hub::polls::ReadId, time::UnixTime};

use super::*;

const URL: &str = "https://forge.example/o/r/pulls/1";
const INTERVAL: Duration = Duration::from_secs(30);

fn at(seconds: u64) -> UnixTime {
    UnixTime::from_seconds(1_800_000_000) + Duration::from_secs(seconds)
}

fn machine(name: &str) -> MemberId {
    MemberId::from(name.to_owned())
}

fn latest(received: u64) -> Latest {
    Latest {
        id: ReadId::from_u128(1),
        received_at: at(received),
        read_at: at(received),
        machine: machine("x"),
        snapshot: serde_json::json!({}),
        state: None,
    }
}

/// What `own` knows of the item, which `pollers` poll and `followers`
/// follow.
fn share(own: &str, pollers: &[&str], followers: &[&str]) -> ItemShare {
    ItemShare {
        own: machine(own),
        url: URL.to_owned(),
        interval: INTERVAL,
        followers: followers.iter().copied().map(machine).collect(),
        pollers: pollers.iter().copied().map(machine).collect(),
        reads: ItemReads::default(),
        wanted_since: at(0),
    }
}

/// The poller of each rank, first to last.
fn ranked(pollers: &[&str], followers: &[&str]) -> Vec<String> {
    let pollers: Vec<_> = pollers.iter().copied().map(machine).collect();
    let followers: Vec<_> = followers.iter().copied().map(machine).collect();
    let ranked = ranking(URL, &pollers, &followers, &BTreeSet::new());
    ranked
        .into_iter()
        .map(|poller| poller.to_string())
        .collect()
}

#[test]
fn a_machine_that_cannot_reach_the_forge_takes_the_latest_read_or_waits_for_one() {
    let mut item = share("a", &["b"], &["a"]);
    assert_eq!(turn(&item, at(500)), Turn::Wait);
    item.reads.latest = Some(latest(10));
    assert_eq!(turn(&item, at(500)), Turn::Take(latest(10)));
}

#[test]
fn a_machine_that_cannot_reach_the_forge_takes_a_failure_since_the_latest_read() {
    let failure = Failure {
        id: ReadId::from_u128(2),
        read_at: at(20),
        errors: [("pull request".to_owned(), "HTTP 502".to_owned())].into(),
    };
    let mut item = share("a", &["b"], &["a"]);
    item.reads.failure = Some(failure.clone());
    assert_eq!(turn(&item, at(500)), Turn::TakeFailure(failure.clone()));
    item.reads.latest = Some(latest(10));
    assert_eq!(turn(&item, at(500)), Turn::TakeFailure(failure));
}

#[test]
fn a_machine_reads_for_itself_without_a_poller_or_beside_another_release() {
    let item = share("a", &[], &["a"]);
    assert_eq!(turn(&item, at(0)), Turn::Read);
    let mut item = share("a", &["b"], &["a"]);
    item.reads.refused = true;
    assert_eq!(turn(&item, at(0)), Turn::Read);
}

#[test]
fn the_items_poller_reads_once_its_interval_passed_since_the_latest_read() {
    let [first, second] = <[String; 2]>::try_from(ranked(&["a", "b"], &[])).unwrap();
    let mut item = share(&first, &["a", "b"], &[]);
    assert_eq!(turn(&item, at(0)), Turn::Read, "a first read goes at once");
    item.reads.latest = Some(latest(100));
    assert_eq!(turn(&item, at(114)), Turn::Take(latest(100)));
    assert_eq!(
        turn(&item, at(115)),
        Turn::Read,
        "a poll half an interval early reads"
    );

    let mut next = share(&second, &["a", "b"], &[]);
    next.reads.latest = Some(latest(100));
    assert_eq!(turn(&next, at(144)), Turn::Take(latest(100)));
    assert_eq!(
        turn(&next, at(145)),
        Turn::Read,
        "it takes over a grace period later"
    );
}

#[test]
fn a_failed_read_hands_the_item_to_the_next_poller_at_once() {
    let [first, second] = <[String; 2]>::try_from(ranked(&["a", "b"], &[])).unwrap();
    let mut next = share(&second, &["a", "b"], &[]);
    next.reads.latest = Some(latest(100));
    next.reads.failed.insert(machine(&first));
    assert_eq!(turn(&next, at(115)), Turn::Read);

    next.reads.failed.insert(machine(&second));
    assert_eq!(turn(&next, at(115)), Turn::Take(latest(100)));
    assert_eq!(
        turn(&next, at(145)),
        Turn::Read,
        "once every poller failed, they read again in rank"
    );
}

#[test]
fn pollers_that_follow_the_item_rank_first() {
    for follower in ["a", "b", "c"] {
        assert_eq!(ranked(&["a", "b", "c"], &[follower])[0], follower);
    }
}

proptest! {
    #![proptest_config(shoal_core::test_support::properties::config())]

    /// Every machine ranks the pollers alike, whatever order it lists them in.
    #[test]
    fn every_machine_ranks_the_pollers_alike(
        names in proptest::collection::btree_set("[a-f]{1,3}", 1..6),
        followers in proptest::collection::vec("[a-f]{1,3}", 0..4),
        url in "[a-z/]{1,20}",
        rotation in 0usize..6,
    ) {
        let pollers: Vec<MemberId> = names.iter().cloned().map(MemberId::from).collect();
        let followers: Vec<MemberId> = followers.into_iter().map(MemberId::from).collect();
        let mut listed = pollers.clone();
        let turned = rotation % listed.len();
        listed.rotate_left(turned);
        listed.reverse();
        let none = BTreeSet::new();
        let ranked = ranking(&url, &pollers, &followers, &none);
        prop_assert_eq!(&ranked, &ranking(&url, &listed, &followers, &none));
        prop_assert_eq!(ranked.len(), pollers.len());
        let follows: Vec<bool> = ranked.iter().map(|poller| followers.contains(poller)).collect();
        prop_assert!(follows.windows(2).all(|pair| pair[0] || !pair[1]), "{:?}", follows);
    }

    /// Within an interval of its being due, only the item's poller reads it,
    /// so a hub reads each item once per interval while its poller answers.
    #[test]
    fn only_the_items_poller_reads_within_an_interval_of_its_turn(
        names in proptest::collection::btree_set("[a-f]{1,3}", 1..6),
        followers in proptest::collection::vec("[a-f]{1,3}", 0..4),
        received in 0u64..1000,
        offset in 0u64..30,
    ) {
        let pollers: Vec<&str> = names.iter().map(String::as_str).collect();
        let followers: Vec<&str> = followers.iter().map(String::as_str).collect();
        let now = at(received + 15 + offset);
        let readers: Vec<&str> = (pollers.iter().copied())
            .filter(|own| {
                let mut item = share(own, &pollers, &followers);
                item.reads.latest = Some(latest(received));
                turn(&item, now) == Turn::Read
            })
            .collect();
        let first = ranked(&pollers, &followers).remove(0);
        prop_assert_eq!(readers, vec![first.as_str()]);
    }

    /// However many reads failed, and whichever failures each machine
    /// heard of, every poller reads once as many intervals passed as there
    /// are pollers, so no item waits on pollers that wait on each other.
    #[test]
    fn every_poller_reads_by_its_last_turn_whichever_failures_it_heard_of(
        names in proptest::collection::btree_set("[a-f]{1,3}", 1..6),
        heard in proptest::collection::vec(proptest::collection::btree_set("[a-f]{1,3}", 0..6), 6),
        received in 0u64..1000,
    ) {
        let pollers: Vec<&str> = names.iter().map(String::as_str).collect();
        let now = at(received + 30 * pollers.len() as u64);
        for (own, failed) in pollers.iter().zip(heard) {
            let mut item = share(own, &pollers, &[]);
            item.reads.latest = Some(latest(received));
            item.reads.failed = failed.into_iter().map(MemberId::from).collect();
            prop_assert_eq!(turn(&item, now), Turn::Read, "{} at its last turn", own);
        }
    }
}
