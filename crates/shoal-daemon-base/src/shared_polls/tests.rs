use super::*;
use shoal_forge_types::items::link::LinkKind;
use shoal_protocol::hub::polls::LINK_TRANSIT;

fn at(seconds: i64) -> UnixTime {
    UnixTime::from_seconds(1_800_000_000 + seconds)
}

fn machine(name: &str) -> MemberId {
    MemberId::from(name.to_owned())
}

fn follow(url: &str, interval_seconds: u64) -> Follow {
    Follow {
        url: url.to_owned(),
        kind: LinkKind::Pr,
        host: "forge.example".to_owned(),
        interval_seconds,
    }
}

fn polls(name: &str, follows: Vec<Follow>, hosts: &[&str]) -> MachinePolls {
    MachinePolls {
        machine: machine(name),
        report: PollsReport {
            follows,
            hosts: hosts.iter().map(|host| (*host).to_owned()).collect(),
            queues: Vec::new(),
            gates: None,
        },
    }
}

fn read(url: &str, version: &str, outcome: ReadOutcome) -> SharedRead {
    SharedRead {
        url: url.to_owned(),
        version: version.to_owned(),
        age_millis: 0,
        outcome,
    }
}

fn whole() -> ReadOutcome {
    ReadOutcome::Read {
        snapshot: serde_json::json!({"comments": {}}),
        state: Some(SnapshotState::Open),
    }
}

/// A whole read of the PR this machine made, beginning now.
fn unsent() -> Unsent {
    Unsent::new(PR.to_owned(), whole(), Instant::now())
}

fn failed() -> ReadOutcome {
    ReadOutcome::Failed {
        errors: BTreeMap::from([("pull request".to_owned(), "HTTP 502".to_owned())]),
    }
}

const PR: &str = "https://forge.example/o/r/pulls/1";

#[test]
fn a_machine_without_the_hubs_news_knows_no_item() {
    let shared = SharedPolls::default();
    assert_eq!(shared.item(&follow(PR, 30), at(0)), None);
    shared.join(machine("a"));
    shared.leave();
    assert_eq!(shared.item(&follow(PR, 30), at(0)), None);
}

#[test]
fn an_item_lists_its_followers_and_its_forges_pollers_with_the_shortest_interval() {
    let shared = SharedPolls::default();
    shared.join(machine("a"));
    shared.take(
        PollNews::Roster(vec![
            polls("b", vec![follow(PR, 20)], &["forge.example"]),
            polls("c", vec![], &["forge.example", "other.example"]),
            polls("d", vec![], &["other.example"]),
            // What the hub last heard of this machine yields to what it announces now.
            polls("a", vec![], &["forge.example"]),
        ]),
        at(0),
    );
    shared.announce_follows(vec![follow(PR, 30)]);
    let item = shared.item(&follow(PR, 30), at(5)).unwrap();
    assert_eq!(item.followers, vec![machine("b"), machine("a")]);
    assert_eq!(item.pollers, vec![machine("b"), machine("c")]);
    assert_eq!(item.interval, Duration::from_secs(20));
    assert_eq!(item.wanted_since, at(5));
    let later = shared.item(&follow(PR, 30), at(9)).unwrap();
    assert_eq!(later.wanted_since, at(5), "{later:?}");
}

#[test]
fn a_whole_read_clears_the_failures_before_it_and_the_wait_for_it() {
    let shared = SharedPolls::default();
    shared.join(machine("a"));
    shared.take(
        PollNews::Roster(vec![polls("b", vec![follow(PR, 30)], &[])]),
        at(0),
    );
    shared.item(&follow(PR, 30), at(0));
    let failed = read(PR, RELEASE, failed());
    shared.take(
        PollNews::Read {
            machine: machine("b"),
            read: failed,
        },
        at(1),
    );
    let item = shared.item(&follow(PR, 30), at(2)).unwrap();
    assert_eq!(item.reads.failed, BTreeSet::from([machine("b")]));
    let failure = item.reads.failure.map(|failure| failure.errors);
    assert_eq!(
        failure,
        Some(BTreeMap::from([(
            "pull request".to_owned(),
            "HTTP 502".to_owned()
        )]))
    );
    assert_eq!(item.wanted_since, at(0));

    shared.share(unsent(), at(3));
    let item = shared.item(&follow(PR, 30), at(4)).unwrap();
    assert!(
        item.reads.failed.is_empty() && item.reads.failure.is_none(),
        "{item:?}"
    );
    let latest = item.reads.latest.unwrap();
    assert_eq!((latest.machine, latest.received_at), (machine("a"), at(3)));
}

#[test]
fn a_received_read_began_its_age_before_it_arrived() {
    let shared = SharedPolls::default();
    shared.join(machine("a"));
    let read = SharedRead {
        age_millis: 4_000,
        ..read(PR, RELEASE, whole())
    };
    shared.take(
        PollNews::Read {
            machine: machine("b"),
            read,
        },
        at(10),
    );
    let item = shared.item(&follow(PR, 30), at(10)).unwrap();
    let began = at(6) - LINK_TRANSIT;
    assert_eq!(item.reads.latest.map(|latest| latest.read_at), Some(began));
}

#[test]
fn a_read_that_began_before_the_latest_whole_read_is_ignored() {
    let shared = SharedPolls::default();
    shared.join(machine("a"));
    let aged = |age_millis, outcome| PollNews::Read {
        machine: machine("b"),
        read: SharedRead {
            age_millis,
            ..read(PR, RELEASE, outcome)
        },
    };
    shared.take(aged(0, whole()), at(10));
    shared.take(aged(3_000, whole()), at(11));
    shared.take(aged(3_000, failed()), at(11));
    let item = shared.item(&follow(PR, 30), at(11)).unwrap();
    assert!(item.reads.failed.is_empty(), "{item:?}");
    let latest = item.reads.latest.unwrap();
    assert_eq!(
        (latest.read_at, latest.received_at),
        (at(10) - LINK_TRANSIT, at(10))
    );
}

#[test]
fn a_read_older_than_one_made_before_the_link_reopened_is_ignored() {
    let shared = SharedPolls::default();
    shared.announce_follows(vec![follow(PR, 30)]);
    // Made while no hub's news reached the machine.
    shared.share(unsent(), at(10));
    shared.join(machine("a"));
    let crossed = SharedRead {
        age_millis: 5_000,
        ..read(PR, RELEASE, whole())
    };
    shared.take(
        PollNews::Read {
            machine: machine("b"),
            read: crossed,
        },
        at(12),
    );
    let item = shared.item(&follow(PR, 30), at(12)).unwrap();
    assert_eq!(item.reads.latest, None);
}

#[test]
fn a_read_from_another_release_is_refused() {
    let shared = SharedPolls::default();
    shared.join(machine("a"));
    shared.take(
        PollNews::Roster(vec![polls("b", vec![follow(PR, 30)], &[])]),
        at(0),
    );
    let other = read(PR, "0.0.1", whole());
    shared.take(
        PollNews::Read {
            machine: machine("b"),
            read: other,
        },
        at(1),
    );
    let item = shared.item(&follow(PR, 30), at(2)).unwrap();
    assert!(item.reads.refused, "{item:?}");
    assert_eq!(item.reads.latest, None);
}

#[test]
fn a_roster_forgets_the_reads_of_items_nobody_follows() {
    let shared = SharedPolls::default();
    shared.join(machine("a"));
    shared.take(
        PollNews::Roster(vec![polls("b", vec![follow(PR, 30)], &[])]),
        at(0),
    );
    let mut reads = shared.reads_to_share();
    shared.share(unsent(), at(1));
    assert_eq!(reads.try_recv().unwrap().url, PR);
    shared.take(PollNews::Roster(vec![]), at(2));
    let item = shared.item(&follow(PR, 30), at(3)).unwrap();
    assert_eq!(item.reads, ItemReads::default());
}

#[test]
fn a_machine_polls_for_others_the_items_on_its_hosts_it_does_not_follow() {
    let shared = SharedPolls::default();
    shared.join(machine("a"));
    let other = "https://forge.example/o/r/pulls/2";
    let elsewhere = Follow {
        host: "other.example".to_owned(),
        ..follow("https://other.example/o/r/pulls/3", 30)
    };
    shared.take(
        PollNews::Roster(vec![
            polls("b", vec![follow(PR, 30), follow(other, 60)], &[]),
            polls("c", vec![follow(other, 20), elsewhere], &[]),
        ]),
        at(0),
    );
    shared.announce_follows(vec![follow(PR, 30)]);
    let polled = shared.followed_elsewhere(&["forge.example".to_owned()]);
    assert_eq!(polled, vec![follow(other, 20)]);
}

#[test]
fn announcing_what_it_announced_changes_nothing() {
    let shared = SharedPolls::default();
    let mut announced = shared.announcements();
    shared.announce_hosts(vec!["forge.example".to_owned(), "forge.example".to_owned()]);
    assert!(announced.has_changed().unwrap());
    announced.borrow_and_update();
    shared.announce_hosts(vec!["forge.example".to_owned()]);
    shared.announce_follows(vec![]);
    assert!(!announced.has_changed().unwrap());
}

#[tokio::test(start_paused = true)]
async fn a_read_waiting_to_be_sent_ages_until_it_is_sent() {
    let shared = SharedPolls::default();
    shared.join(machine("a"));
    let mut reads = shared.reads_to_share();
    shared.share(unsent(), at(0));
    tokio::time::advance(std::time::Duration::from_secs(7)).await;
    let sent = reads.recv().await.unwrap().aged();
    assert_eq!(sent.age_millis, 7_000);
}

#[test]
fn a_queue_ranks_the_machines_that_announce_it() {
    const QUEUE: &str = "forge.example/o/r";
    let shared = SharedPolls::default();
    shared.announce_queues(vec![QUEUE.to_owned()]);
    assert_eq!(shared.queue_drivers(QUEUE), None);
    shared.join(machine("a"));
    // Before the hub's first roster, this machine knows of no other driver.
    assert_eq!(shared.queue_drivers(QUEUE), None);
    let announcing = |name: &str, queues: &[&str]| MachinePolls {
        machine: machine(name),
        report: PollsReport {
            queues: queues.iter().map(|queue| (*queue).to_owned()).collect(),
            ..PollsReport::default()
        },
    };
    shared.take(
        PollNews::Roster(vec![
            announcing("b", &[QUEUE]),
            announcing("c", &["forge.example/o/other"]),
            // What the hub last heard of this machine yields to what it announces now.
            announcing("a", &[]),
        ]),
        at(0),
    );
    let drivers = shared.queue_drivers(QUEUE).unwrap();
    assert_eq!(drivers.own, machine("a"));
    assert_eq!(drivers.drivers, vec![machine("b"), machine("a")]);
    shared.announce_queues(Vec::new());
    assert_eq!(
        shared.queue_drivers(QUEUE).unwrap().drivers,
        vec![machine("b")]
    );
}

#[test]
fn every_machines_gate_verdicts_are_heard_once_the_hub_tells_them() {
    use shoal_protocol::hub::polls::{GateAnnouncement, GateSource, GateVerdict};
    let own = GateAnnouncement {
        verdicts: vec![GateVerdict {
            pr: "https://forge.example/o/r/pulls/1".to_owned(),
            head: "abc".into(),
            source: GateSource::Owner,
            cleared: true,
        }],
        unread: Vec::new(),
    };
    let shared = SharedPolls::default();
    assert_eq!(shared.own_gates(), None);
    shared.announce_gates(Some(own.clone()));
    assert_eq!(shared.own_gates(), Some(own.clone()));
    assert_eq!(shared.heard_gates(), None);
    shared.join(machine("a"));
    assert_eq!(shared.heard_gates(), None);
    let unread = GateAnnouncement {
        verdicts: Vec::new(),
        unread: vec!["forge.example/o/r".to_owned()],
    };
    let gating = |name: &str, gates: Option<GateAnnouncement>| MachinePolls {
        machine: machine(name),
        report: PollsReport {
            gates,
            ..PollsReport::default()
        },
    };
    shared.take(
        PollNews::Roster(vec![
            gating("b", Some(unread.clone())),
            gating("c", None),
            // What the hub last heard of this machine yields to what it announces now.
            gating("a", None),
        ]),
        at(0),
    );
    assert_eq!(
        shared.heard_gates(),
        Some(vec![Some(unread), None, Some(own)])
    );
}

#[test]
fn the_drivers_last_heard_outlive_the_link() {
    const QUEUE: &str = "forge.example/o/r";
    let shared = SharedPolls::default();
    assert_eq!(shared.others_last_heard(QUEUE), 0);
    shared.join(machine("a"));
    let announcing = |name: &str, queues: &[&str]| MachinePolls {
        machine: machine(name),
        report: PollsReport {
            queues: queues.iter().map(|queue| (*queue).to_owned()).collect(),
            ..PollsReport::default()
        },
    };
    shared.take(
        PollNews::Roster(vec![
            announcing("a", &[QUEUE]),
            announcing("b", &[QUEUE]),
            announcing("c", &[QUEUE]),
            announcing("d", &["forge.example/o/other"]),
        ]),
        at(0),
    );
    shared.leave();

    assert_eq!(shared.queue_drivers(QUEUE), None);
    assert_eq!(shared.others_last_heard(QUEUE), 2);
}
