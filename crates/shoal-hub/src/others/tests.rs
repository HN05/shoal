use std::{
    collections::{BTreeMap, VecDeque},
    sync::Arc,
    time::Duration,
};

use anyhow::Context as _;
use futures_util::FutureExt as _;
use shoal_core::test_support::stalls::guard;
use shoal_protocol::{
    hub::link::{Call, Reply},
    subscriptions::{
        catch_up::{CatchUp, Delivery, Reach, RecordNews},
        changes::{Change, Member},
        cursors::{Cursor, LogId},
        records::Record,
    },
};
use shoal_replica::session::Freshness;
use shoal_store::State;
use tokio::{task::JoinHandle, time::Instant};

use super::{following::Following, peers::Peer, *};
use crate::{
    replica::tests::{age_rows, laptop, repository, snapshot},
    session::{self, Side},
    space_outlines::tests::workspace,
    stand_in::{self, StandIn},
    streams::Answering,
    test_support::{record_machine, save_membership, serve_welcomed},
};

pub(crate) const HUB_KEY: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

fn phone() -> MemberId {
    MemberId::from("phone".to_owned())
}

fn hub_config() -> Config {
    Config::from_toml("[machine.hub]\nenabled = true").unwrap()
}

/// A hub that admitted the laptop and the phone.
async fn hub(root: &tempfile::TempDir) -> Arc<Hub> {
    let hub = stand_in::hub(root, hub_config()).await;
    let key = |byte: u8| {
        let key = shoal_protocol::hub::PublicKey::try_from([byte; 32].as_slice());
        key.unwrap().to_string()
    };
    let admitted = hub.store.write(move |tx| {
        record_machine(tx, "laptop", &key(3))?;
        record_machine(tx, "phone", &key(4))
    });
    admitted.await.unwrap();
    hub
}

/// The phone's daemon, joined to the network, with its store in `root`.
async fn member(root: &tempfile::TempDir) -> Arc<Hub> {
    let member = stand_in::hub(root, Config::default()).await;
    join(&member, "phone").await;
    member
}

async fn join(hub: &Hub, member: &'static str) {
    let joined = hub
        .store
        .write(move |tx| save_membership(tx, member, member, ("http://hub", HUB_KEY)));
    joined.await.unwrap();
}

/// The daemon's part that keeps the other machines' records.
fn keeping(hub: &Arc<Hub>) -> JoinHandle<()> {
    let hub = hub.clone();
    tokio::spawn(async move { hub.keep_other_records(&StandIn::default()).await })
}

/// An open link between a member and the hub, which ends when dropped.
struct Joined {
    served: [JoinHandle<()>; 2],
}

impl Drop for Joined {
    fn drop(&mut self) {
        for served in &self.served {
            served.abort();
        }
    }
}

async fn link(member: &Arc<Hub>, hub: &Arc<Hub>) -> Joined {
    let (ours, theirs) = tokio::io::duplex(1 << 20);
    let (calls, served) = session::open(ours, Side::Member, "the hub");
    let near = tokio::spawn({
        let (member, calls) = (member.clone(), calls.clone());
        async move {
            let answer = |_: Call, _: Answering| std::future::ready((Reply::Left, ()));
            let pending = std::future::pending();
            session::serve(served, &calls, &Default::default(), answer, pending).await;
            member.member.down(None);
        }
    });
    let (answering, served) = session::open(theirs, Side::Hub, "the phone");
    let far = tokio::spawn({
        let hub = hub.clone();
        async move {
            let answer = |call: Call, answering: Answering| {
                assert!(matches!(call, Call::FollowRecords | Call::Ping), "{call:?}");
                if matches!(call, Call::FollowRecords) {
                    hub.serve_records(phone(), answering.streams(true));
                    return std::future::ready((Reply::Streaming, ()));
                }
                std::future::ready((Reply::Left, ()))
            };
            let pending = std::future::pending();
            session::serve(served, &answering, &Default::default(), answer, pending).await;
        }
    });
    serve_welcomed(member, calls).await;
    Joined {
        served: [near, far],
    }
}

/// Wait until the records `hub` offers are as `wanted`.
async fn until(hub: &Hub, what: &str, wanted: impl Fn(&OtherRecords) -> bool) -> Arc<OtherRecords> {
    let settled = async {
        let (mut records, mut changes) = hub.follow_other_records().await;
        while !wanted(&records) {
            records = changes.recv().await.unwrap().records;
        }
        records
    };
    guard(what.to_owned(), settled).await
}

fn names(records: &OtherRecords) -> Vec<String> {
    let laptop = laptop();
    let members = records.records().members_of(Some(&laptop));
    let name = |member: &Member| match &member.record {
        Record::Repository(repository) => repository.name.clone(),
        _ => None,
    };
    members.filter_map(name).collect()
}

fn freshness(records: &OtherRecords) -> Option<Freshness> {
    let laptop = laptop();
    let mut machines = records.machines();
    machines.find_map(|(machine, freshness)| (*machine == laptop).then_some(freshness)?)
}

fn stored(state: &State) -> Vec<String> {
    (records::of(state, &laptop()))
        .map(|record| record.id.clone())
        .collect()
}

fn sent(log: &LogId, sequence: i64, names: &[&str]) -> Delivery {
    let members = names.iter().map(|name| repository(name, name)).collect();
    snapshot(log, sequence, members)
}

#[tokio::test]
async fn a_member_keeps_the_other_machines_records_and_tells_readers_each_change() {
    let (hub_root, root) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (hub, member) = (hub(&hub_root).await, member(&root).await);
    let view = LogId::generate();
    let mut pushing = hub.pushing(laptop());
    pushing.take(sent(&view, 1, &["app"])).await.unwrap();
    let keeping = keeping(&member);
    let _link = link(&member, &hub).await;
    let current = until(&member, "the laptop's records", |records| {
        freshness(records) == Some(Freshness::Current)
    })
    .await;
    assert_eq!(names(&current), ["app"]);
    assert_eq!(stored(&member.store.state()), ["app"]);

    let (_, mut changes) = member.follow_other_records().await;
    (pushing.take(sent(&view, 2, &["tool"]))).await.unwrap();
    let change = guard("the laptop's change", changes.recv()).await.unwrap();
    let keys: Vec<(bool, String)> = (change.changes.iter())
        .flat_map(|batch| &batch.changes)
        .map(|change| (matches!(change, Change::Put(_)), change.key().id))
        .collect();
    assert_eq!(keys, [(false, "app".into()), (true, "tool".into())]);
    assert_eq!(names(&change.records), ["tool"]);
    assert_eq!(stored(&member.store.state()), ["tool"]);
    pushing.end().await;
    keeping.abort();
}

#[tokio::test]
async fn a_member_that_loses_its_link_or_restarts_keeps_the_records_as_stale() {
    let (hub_root, root) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let hub = hub(&hub_root).await;
    let view = LogId::generate();
    let mut pushing = hub.pushing(laptop());
    pushing.take(sent(&view, 1, &["app"])).await.unwrap();

    let first = member(&root).await;
    let keeps = keeping(&first);
    let open = link(&first, &hub).await;
    let current = |records: &OtherRecords| freshness(records) == Some(Freshness::Current);
    until(&first, "the laptop's records", current).await;
    drop(open);
    let lost = until(&first, "the records to go stale", |records| {
        !current(records)
    })
    .await;
    assert_eq!(names(&lost), ["app"]);
    let stale = freshness(&lost).unwrap();
    assert!(matches!(stale, Freshness::Stale { .. }), "{stale:?}");
    keeps.abort();
    let _ = keeps.await;
    first.store.shutdown().await;

    let second = stand_in::hub(&root, Config::default()).await;
    let keeps = keeping(&second);
    let restored = second.other_records().await;
    assert_eq!(names(&restored), ["app"]);
    assert_eq!(freshness(&restored), Some(stale));

    (pushing.take(sent(&view, 2, &["app", "tool"])))
        .await
        .unwrap();
    let _link = link(&second, &hub).await;
    let caught_up = until(&second, "the laptop's records again", current).await;
    assert_eq!(names(&caught_up), ["app", "tool"]);
    pushing.end().await;
    keeps.abort();
}

#[tokio::test]
async fn a_member_that_leaves_or_joins_anew_drops_every_record() {
    let (hub_root, root) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (hub, member) = (hub(&hub_root).await, member(&root).await);
    let view = LogId::generate();
    hub.take_delivery(sent(&view, 1, &["app"])).await.unwrap();
    let keeping = keeping(&member);
    let _link = link(&member, &hub).await;
    until(&member, "the laptop's records", |records| {
        names(records) == ["app"]
    })
    .await;

    join(&member, "tablet").await;

    until(&member, "the records to go", |records| {
        records.machines().next().is_none() && names(records).is_empty()
    })
    .await;
    assert!(records::sources(&member.store.state()).next().is_none());
    assert!(stored(&member.store.state()).is_empty());
    keeping.abort();
}

#[test]
fn leaving_and_a_revocation_drop_every_stored_record() {
    for leave in [
        membership::forget as fn(&shoal_store::Write<'_>) -> Result<()>,
        |tx| membership::revoked(tx, &phone()),
    ] {
        let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
        let tx = crate::test_support::write(&mut db).unwrap();
        save_membership(&tx, "phone", "phone", ("http://hub", HUB_KEY)).unwrap();
        records::put_source(&tx, records::tests::sources().remove(0));
        records::put_record(&tx, records::tests::records().remove(0));

        leave(&tx).unwrap();
        tx.commit().unwrap();

        let tx = crate::test_support::write(&mut db).unwrap();
        assert!(records::sources(&tx.state()).next().is_none());
        assert!(stored(&tx.state()).is_empty());
    }
}

#[tokio::test]
async fn the_hub_s_daemon_reads_its_rows_and_stores_no_second_copy() {
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root).await;
    let own = hub.own_member().await.unwrap();
    let view = LogId::generate();
    let mut pushing = hub.pushing(laptop());
    pushing.take(sent(&view, 1, &["app"])).await.unwrap();

    let keeping = keeping(&hub);

    let whole = guard("the hub's own records", hub.other_records()).await;
    assert_eq!(names(&whole), ["app"]);
    assert_eq!(freshness(&whole), Some(Freshness::Current));
    assert!(whole.machines().all(|(machine, _)| *machine != own));
    pushing.take(sent(&view, 2, &["tool"])).await.unwrap();
    until(&hub, "the laptop's change", |records| {
        names(records) == ["tool"]
    })
    .await;
    assert!(records::sources(&hub.store.state()).next().is_none());
    pushing.end().await;
    keeping.abort();
}

#[tokio::test]
async fn a_daemon_that_starts_or_stops_being_the_hub_changes_whose_records_it_offers() {
    let root = tempfile::tempdir().unwrap();
    let daemon = hub(&root).await;
    join(&daemon, "phone").await;
    daemon.config.publish(Config::default());
    let rows = spaces_of(laptop(), &LogId::generate(), 1, &["fix"]);
    daemon.take_delivery(rows).await.unwrap();
    let listing = [(desk(), Reach::Online)].into();
    let desks = spaces_of(desk(), &LogId::generate(), 1, &["docs"]);
    let mut other_hub =
        Scripted::sending([RecordNews::Listing(listing), RecordNews::Delivery(desks)]);
    let mut following = daemon.stored_following().await.unwrap();
    let as_phone = Keeping::Stored(phone());
    follow_to_its_end(&daemon, &mut other_hub, &mut following, &as_phone).await;
    let keeping = keeping(&daemon);
    let of_member = told_as(&[("docs", "desk", false)]);
    until(&daemon, "the member's records", |records| {
        told(records) == of_member
    })
    .await;

    daemon.config.publish(hub_config());
    until(&daemon, "the hub's rows", |records| {
        told(records) == told_as(&[("fix", "laptop", false)])
    })
    .await;

    daemon.config.publish(Config::default());
    let again = until(&daemon, "the member's records again", |records| {
        told(records) != told_as(&[("fix", "laptop", false)])
    })
    .await;
    assert_eq!(told(&again), of_member);
    keeping.abort();
}

/// When this machine last heard from a [`Scripted`] hub.
const HEARD: UnixTime = UnixTime::from_seconds(1_000);

/// A hub that sends its `news`, then fails.
#[derive(Default)]
struct Scripted {
    news: VecDeque<RecordNews>,
    asked: Vec<CatchUp>,
}

impl Scripted {
    fn sending(news: impl IntoIterator<Item = RecordNews>) -> Self {
        Self {
            news: news.into_iter().collect(),
            asked: Vec::new(),
        }
    }
}

impl Peer for Scripted {
    async fn news(&mut self) -> Result<RecordNews> {
        self.news.pop_front().context("the script ended")
    }

    async fn ask(&mut self, catch_up: CatchUp) -> Result<()> {
        self.asked.push(catch_up);
        Ok(())
    }

    fn heard(&self) -> UnixTime {
        HEARD
    }
}

/// A hub that sends its `news`, then only answers pings until it fails.
struct Silent {
    news: VecDeque<RecordNews>,
    opened: Instant,
    fails: Instant,
}

impl Peer for Silent {
    async fn news(&mut self) -> Result<RecordNews> {
        if let Some(news) = self.news.pop_front() {
            return Ok(news);
        }
        tokio::time::sleep_until(self.fails).await;
        anyhow::bail!("the hub failed")
    }

    async fn ask(&mut self, _: CatchUp) -> Result<()> {
        Ok(())
    }

    fn heard(&self) -> UnixTime {
        UnixTime::from_seconds(HEARD.seconds() + self.opened.elapsed().as_secs() as i64)
    }
}

/// The hub's listing of the laptop, then its records.
fn laptop_s_news(names: &[&str]) -> [RecordNews; 2] {
    let listing = [(laptop(), Reach::Online)].into();
    let delivery = sent(&LogId::generate(), 1, names);
    [RecordNews::Listing(listing), RecordNews::Delivery(delivery)]
}

/// Follow `peer` until it or a write fails, and return why.
async fn follow_to_its_end(
    hub: &Hub,
    peer: &mut Scripted,
    following: &mut Following,
    keeping: &Keeping,
) -> String {
    let Err(error) = hub.follow_until_lost(peer, following, keeping).await;
    error.to_string()
}

/// Until when the store says the laptop's records were current.
fn stored_time(hub: &Hub) -> Option<UnixTime> {
    let state = hub.store.state();
    records::source(&state, &laptop()).map(|source| source.last_current)
}

#[tokio::test]
async fn a_hub_that_fails_before_its_first_listing_offers_no_records_yet() {
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root).await;
    let keeping = Keeping::Rows;
    let mut following = Following::default();

    let mut failing = Scripted::default();
    follow_to_its_end(&hub, &mut failing, &mut following, &keeping).await;
    assert!(hub.other_records().now_or_never().is_none());

    let mut serving = Scripted::sending(laptop_s_news(&["app"]));
    follow_to_its_end(&hub, &mut serving, &mut following, &keeping).await;
    let whole = hub.other_records().now_or_never().unwrap();
    assert_eq!(names(&whole), ["app"]);
}

#[tokio::test]
async fn a_step_whose_write_fails_is_neither_offered_nor_skipped() {
    let root = tempfile::tempdir().unwrap();
    let member = member(&root).await;
    let keeping = Keeping::Stored(phone());
    let mut following = member.stored_following().await.unwrap();
    member.offer_stored(&mut following);
    join(&member, "tablet").await;

    let mut serving = Scripted::sending(laptop_s_news(&["app"]));
    let error = follow_to_its_end(&member, &mut serving, &mut following, &keeping).await;
    assert_eq!(error, "this machine is no longer phone in the network");
    let offered = member.other_records().await;
    assert!(names(&offered).is_empty());
    assert_eq!(freshness(&offered), None);

    let mut reopened = Scripted::default();
    follow_to_its_end(&member, &mut reopened, &mut following, &keeping).await;
    assert_eq!(reopened.asked, [CatchUp::Snapshot(Some(laptop()))]);
}

#[tokio::test]
async fn records_are_stale_since_the_machine_last_heard_from_a_lost_hub() {
    let root = tempfile::tempdir().unwrap();
    let member = member(&root).await;
    let mut following = member.stored_following().await.unwrap();
    member.offer_stored(&mut following);

    let mut serving = Scripted::sending(laptop_s_news(&["app"]));
    let keeping = Keeping::Stored(phone());
    follow_to_its_end(&member, &mut serving, &mut following, &keeping).await;

    let offered = member.other_records().await;
    let stale = Freshness::Stale {
        last_current: HEARD,
    };
    assert_eq!(freshness(&offered), Some(stale));
    assert_eq!(stored_time(&member), Some(HEARD));
}

#[tokio::test]
async fn the_stored_time_of_current_records_moves_on_while_the_hub_sends_nothing() {
    let root = tempfile::tempdir().unwrap();
    let member = member(&root).await;
    let mut following = member.stored_following().await.unwrap();
    tokio::time::pause();
    let opened = Instant::now();
    let mut silent = Silent {
        news: laptop_s_news(&["app"]).into(),
        opened,
        fails: opened + Duration::from_secs(9 * 60 + 30),
    };

    let keeping = Keeping::Stored(phone());
    let Err(error) = member.follow(&mut silent, &mut following, &keeping).await;

    assert_eq!(error.to_string(), "the hub failed");
    let five_minutes_on = UnixTime::from_seconds(HEARD.seconds() + 5 * 60);
    assert_eq!(stored_time(&member), Some(five_minutes_on));
}

#[tokio::test]
async fn a_member_that_becomes_the_hub_offers_its_rows_whatever_network_it_joined() {
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root).await;
    join(&hub, "phone").await;
    let view = LogId::generate();
    let mut pushing = hub.pushing(laptop());
    pushing.take(sent(&view, 1, &["app"])).await.unwrap();

    let keeping = keeping(&hub);

    let whole = guard("the hub's own records", hub.other_records()).await;
    assert_eq!(names(&whole), ["app"]);

    join(&hub, "tablet").await;
    pushing.take(sent(&view, 2, &["tool"])).await.unwrap();
    until(&hub, "the laptop's change", |records| {
        names(records) == ["tool"]
    })
    .await;
    pushing.end().await;
    keeping.abort();
}

fn desk() -> MemberId {
    MemberId::from("desk".to_owned())
}

/// A snapshot of `machine`'s workspaces.
fn spaces_of(machine: MemberId, log: &LogId, sequence: i64, ids: &[&str]) -> Delivery {
    let cursor = Cursor {
        machine: Some(machine),
        ..cursor(log, sequence)
    };
    let members = ids.iter().map(|id| workspace(id, id)).collect();
    Delivery::Snapshot { cursor, members }
}

/// Each space the records tell of, with its machine and whether only its
/// outline is left.
fn told(records: &OtherRecords) -> Vec<(String, String, bool)> {
    (records.spaces())
        .map(|space| {
            let outline = matches!(space.copy, SpaceCopy::Outline(_));
            let machine = space.machine.as_str().to_owned();
            (space.copy.id().to_string(), machine, outline)
        })
        .collect()
}

fn told_as(spaces: &[(&str, &str, bool)]) -> Vec<(String, String, bool)> {
    let owned = |(id, machine, outline): &(&str, &str, bool)| {
        ((*id).to_owned(), (*machine).to_owned(), *outline)
    };
    spaces.iter().map(owned).collect()
}

/// Leave the stores of the hub and a member as an update of both does.
async fn update(hub: &Hub, member: &Hub) {
    let aged = hub.store.write(|tx| {
        age_rows(tx, &[laptop(), desk()]);
        records::tests::age(tx);
        Ok(())
    });
    aged.await.unwrap();
    let aged = member.store.write(|tx| {
        records::tests::age(tx);
        Ok(())
    });
    aged.await.unwrap();
}

#[tokio::test]
async fn a_space_taken_over_from_an_offline_machine_stays_with_its_new_one_through_an_update() {
    let (hub_root, root) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (hub, member) = (hub(&hub_root).await, member(&root).await);
    let desk_key = shoal_protocol::hub::PublicKey::try_from([5; 32].as_slice()).unwrap();
    let admitted = (hub.store).write(move |tx| record_machine(tx, "desk", &desk_key.to_string()));
    admitted.await.unwrap();
    let view = LogId::generate();
    let laptops = spaces_of(laptop(), &view, 1, &["fix", "docs", "old"]);
    hub.take_delivery(laptops).await.unwrap();
    let mut pushing = hub.pushing(desk());
    let desks = spaces_of(desk(), &view, 1, &["fix"]);
    pushing.take(desks).await.unwrap();
    let keeps = keeping(&member);
    let open = link(&member, &hub).await;
    let taken_over = told_as(&[
        ("docs", "laptop", false),
        ("fix", "desk", false),
        ("old", "laptop", false),
    ]);
    until(&member, "both machines' records", |records| {
        told(records) == taken_over
    })
    .await;
    drop(open);
    pushing.end().await;
    keeps.abort();
    let _ = keeps.await;

    update(&hub, &member).await;
    let keeps = [keeping(&member), keeping(&hub)];

    let left = told_as(&[
        ("docs", "laptop", true),
        ("fix", "desk", true),
        ("old", "laptop", true),
    ]);
    let outlined = until(&member, "the outlines", |records| told(records) == left).await;
    assert_eq!(outlined.records().members().count(), 0);

    let _link = link(&member, &hub).await;
    let mut pushing = hub.pushing(desk());
    let desks = spaces_of(desk(), &LogId::generate(), 1, &["fix"]);
    pushing.take(desks).await.unwrap();
    let back = told_as(&[
        ("docs", "laptop", true),
        ("fix", "desk", false),
        ("old", "laptop", true),
    ]);
    until(&member, "the desk's record", |records| {
        told(records) == back
    })
    .await;

    let laptops = spaces_of(laptop(), &LogId::generate(), 1, &["docs"]);
    hub.take_delivery(laptops).await.unwrap();
    let whole = told_as(&[("docs", "laptop", false), ("fix", "desk", false)]);
    until(&member, "the laptop's record", |records| {
        told(records) == whole
    })
    .await;
    pushing.end().await;
    keeps.iter().for_each(JoinHandle::abort);
}

#[tokio::test]
async fn a_machine_the_hub_no_longer_lists_takes_its_outlines_along() {
    let root = tempfile::tempdir().unwrap();
    let member = member(&root).await;
    let keeping = Keeping::Stored(phone());
    let mut following = member.stored_following().await.unwrap();
    let listing = [(laptop(), Reach::Online)].into();
    let laptops = spaces_of(laptop(), &LogId::generate(), 1, &["fix"]);
    let mut serving =
        Scripted::sending([RecordNews::Listing(listing), RecordNews::Delivery(laptops)]);
    follow_to_its_end(&member, &mut serving, &mut following, &keeping).await;
    let aged = member.store.write(|tx| {
        records::tests::age(tx);
        Ok(())
    });
    aged.await.unwrap();
    let mut following = member.stored_following().await.unwrap();
    member.offer_stored(&mut following);
    let left = member.other_records().await;
    assert_eq!(told(&left), told_as(&[("fix", "laptop", true)]));

    let mut without = Scripted::sending([RecordNews::Listing(BTreeMap::new())]);
    follow_to_its_end(&member, &mut without, &mut following, &keeping).await;

    assert_eq!(told(&*member.other_records().await), []);
}

#[tokio::test]
async fn the_hub_s_daemon_tells_the_outlines_of_rows_another_release_wrote() {
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root).await;
    let sent = spaces_of(laptop(), &LogId::generate(), 1, &["fix"]);
    hub.take_delivery(sent).await.unwrap();
    let keeps = keeping(&hub);
    let whole = guard("the hub's own records", hub.other_records()).await;
    assert_eq!(told(&whole), told_as(&[("fix", "laptop", false)]));
    keeps.abort();
    let _ = keeps.await;
    let aged = hub.store.write(|tx| {
        age_rows(tx, &[laptop()]);
        Ok(())
    });
    aged.await.unwrap();

    let keeps = keeping(&hub);

    let outlined = told_as(&[("fix", "laptop", true)]);
    let after = until(&hub, "the outlines", |records| told(records) == outlined).await;
    assert!(matches!(freshness(&after), Some(Freshness::Stale { .. })));
    keeps.abort();
}

/// A cursor of the laptop's records in the hub's numbering.
pub(super) fn cursor(log: &LogId, sequence: i64) -> Cursor {
    match snapshot(log, sequence, Vec::new()) {
        Delivery::Snapshot { cursor, .. } | Delivery::Batch { cursor, .. } => cursor,
    }
}
