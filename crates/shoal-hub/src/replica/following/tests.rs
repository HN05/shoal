use shoal_core::test_support::stalls::guard;
use shoal_protocol::{
    hub::{PublicKey, link::Joining},
    subscriptions::{catch_up::Delivery, cursors::LogId, records::Record, replica::Replica},
};
use shoal_replica::session::{Freshness, Session};

use super::*;
use crate::replica::tests::{age_rows, laptop, repository, snapshot};
use crate::{stand_in, streams, test_support::record_machine, time::UnixTime};

/// A member that follows the hub's replica as a member's daemon will: its
/// session asks, and the replica takes what the hub delivers.
struct Follower {
    news: Messages,
    catch_ups: Outgoing,
    session: Session,
    replica: Replica,
    listing: BTreeMap<MemberId, Reach>,
    listings: usize,
    /// The machines the hub said it cannot read.
    unreadable: Vec<MemberId>,
}

impl Follower {
    async fn following(hub: &Arc<Hub>, follower: &str) -> Self {
        let (to_hub, catch_ups) = streams::pair();
        let (news, from_hub) = streams::pair();
        let streams = (from_hub, Some(to_hub));
        hub.serve_records(MemberId::from(follower.to_owned()), streams);
        let mut follower = Self {
            news: Messages::new(news),
            catch_ups,
            session: Session::default(),
            replica: Replica::default(),
            listing: BTreeMap::new(),
            listings: 0,
            unreadable: Vec::new(),
        };
        let asked = follower.session.opened();
        follower.ask(asked).await;
        follower
    }

    async fn ask(&mut self, catch_ups: Vec<CatchUp>) {
        for catch_up in catch_ups {
            write_message(&mut self.catch_ups, &catch_up).await.unwrap();
        }
    }

    async fn take_next(&mut self) {
        let news = self.news.next::<RecordNews>().await.unwrap();
        let outcome = match news.expect("the hub ended the stream") {
            RecordNews::Listing(listing) => {
                self.listing = listing.clone();
                self.listings += 1;
                let listing = (listing.into_iter())
                    .map(|(machine, reach)| (Some(machine), reach))
                    .collect();
                self.session.listed(listing, &mut self.replica)
            }
            RecordNews::Delivery(delivery) => self.session.delivered(delivery, &mut self.replica),
            RecordNews::Unreadable(machine) => {
                self.session.unreadable(Some(&machine));
                self.unreadable.push(machine);
                Default::default()
            }
        };
        self.ask(outcome.catch_up).await;
    }

    /// Take what the hub sends until the replica holds the laptop's `app`
    /// repository under `name`.
    async fn until_app_named(&mut self, name: &str) {
        while self.app_name().as_deref() != Some(name) {
            self.take_next().await;
        }
    }

    /// Take what the hub sends until its listing gives the laptop a reach
    /// that `wanted` accepts.
    async fn until_laptop_listed(&mut self, wanted: impl Fn(Option<&Reach>) -> bool) {
        self.until_listed(&laptop(), wanted).await;
    }

    /// Take what the hub sends until its listing gives `machine` a reach
    /// that `wanted` accepts.
    async fn until_listed(&mut self, machine: &MemberId, wanted: impl Fn(Option<&Reach>) -> bool) {
        let listed = async {
            while !wanted(self.listing.get(machine)) {
                self.take_next().await;
            }
        };
        guard(format!("the listing of {machine} the test wants"), listed).await;
    }

    /// Take what the hub sends until its first listing.
    async fn until_first_listing(&mut self) {
        let listed = async {
            while self.listings == 0 {
                self.take_next().await;
            }
        };
        guard("the hub's first listing", listed).await;
    }

    fn app_name(&self) -> Option<String> {
        let laptop = laptop();
        let mut members = self.replica.members_of(Some(&laptop));
        members.find_map(|member| match &member.record {
            Record::Repository(repository) => repository.name.clone(),
            _ => None,
        })
    }
}

fn key(byte: u8) -> String {
    PublicKey::try_from([byte; 32].as_slice())
        .unwrap()
        .to_string()
}

#[tokio::test]
async fn a_follower_catches_up_on_an_offline_machine_and_follows_its_changes() {
    let root = tempfile::tempdir().unwrap();
    let hub = stand_in::hub(&root, Default::default()).await;
    let recorded = hub.store.write(|tx| {
        record_machine(tx, "laptop", &key(2))?;
        record_machine(tx, "phone", &key(3))
    });
    recorded.await.unwrap();
    let view = LogId::generate();
    let sent: Delivery = snapshot(&view, 1, vec![repository("app", "app")]);
    hub.take_delivery(sent).await.unwrap();
    let mut phone = Follower::following(&hub, "phone").await;
    guard("the app's record", phone.until_app_named("app")).await;
    let freshness = phone.session.freshness(Some(&laptop()));
    assert!(
        matches!(freshness, Some(Freshness::Stale { .. })),
        "{freshness:?}"
    );
    let renamed = snapshot(&view, 2, vec![repository("app", "renamed")]);
    hub.take_delivery(renamed).await.unwrap();
    guard("the app's new name", phone.until_app_named("renamed")).await;
}

#[tokio::test]
async fn a_follower_is_listed_a_machine_online_only_while_the_hub_takes_its_push() {
    let root = tempfile::tempdir().unwrap();
    let hub = stand_in::hub(&root, Default::default()).await;
    let recorded = hub.store.write(|tx| {
        record_machine(tx, "laptop", &key(2))?;
        record_machine(tx, "phone", &key(3))
    });
    recorded.await.unwrap();
    let mut phone = Follower::following(&hub, "phone").await;
    let away = |reach: Option<&Reach>| matches!(reach, Some(Reach::Away { .. }));
    phone.until_laptop_listed(away).await;
    let _link = hub.links.register(&laptop(), "laptop").unwrap();
    let mut pushing = hub.pushing(laptop());
    let listed = hub.records_listing(&MemberId::from("phone")).await.unwrap();
    assert!(away(listed.get(&laptop())), "{listed:?}");
    let view = LogId::generate();
    pushing.take(snapshot(&view, 1, Vec::new())).await.unwrap();
    (phone.until_laptop_listed(|reach| matches!(reach, Some(Reach::Online)))).await;
    drop(pushing);
    phone.until_laptop_listed(away).await;
    hub.revoke_member("laptop", None).await.unwrap();
    phone.until_laptop_listed(|reach| reach.is_none()).await;
}

#[tokio::test]
async fn a_machine_back_online_is_listed_after_the_records_it_brought_back() {
    let root = tempfile::tempdir().unwrap();
    let hub = stand_in::hub(&root, Default::default()).await;
    let recorded = hub.store.write(|tx| {
        record_machine(tx, "laptop", &key(2))?;
        record_machine(tx, "phone", &key(3))
    });
    recorded.await.unwrap();
    let view = LogId::generate();
    let sent: Delivery = snapshot(&view, 1, vec![repository("app", "app")]);
    hub.take_delivery(sent).await.unwrap();
    let mut phone = Follower::following(&hub, "phone").await;
    guard("the app's record", phone.until_app_named("app")).await;

    let _link = hub.links.register(&laptop(), "laptop").unwrap();
    let mut pushing = hub.pushing(laptop());
    let renamed = snapshot(&view, 2, vec![repository("app", "renamed")]);
    pushing.take(renamed).await.unwrap();
    (phone.until_laptop_listed(|reach| matches!(reach, Some(Reach::Online)))).await;
    let freshness = phone.session.freshness(Some(&laptop()));
    assert_eq!(
        (phone.app_name().as_deref(), freshness),
        (Some("renamed"), Some(Freshness::Current))
    );
    pushing.end().await;
}

#[tokio::test]
async fn a_machine_that_resumes_with_several_batches_is_listed_online_once_they_arrive() {
    use crate::replica::tests::{counts, push_to, send};
    use crate::stand_in::{StandIn, own_records::OwnView};
    use shoal_protocol::{change_log::Sequence, subscriptions::changes::Change};

    let (hub_root, member_root) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let hub = stand_in::hub(&hub_root, Default::default()).await;
    let recorded = hub.store.write(|tx| {
        record_machine(tx, "laptop", &key(2))?;
        record_machine(tx, "phone", &key(3))
    });
    recorded.await.unwrap();
    let member = stand_in::hub(&member_root, Default::default()).await;
    let view = OwnView::new(Sequence::new(1), vec![repository("app", "app")]);
    let daemon = Arc::new(StandIn::default().viewing(view.clone()));
    let keeping = tokio::spawn({
        let (member, daemon) = (member.clone(), daemon.clone());
        async move { member.keep_view_batches(&*daemon).await }
    });
    tokio::task::yield_now().await;
    let mut phone = Follower::following(&hub, "phone").await;
    let first = push_to(&hub, &member, &daemon);
    let online = |reach: Option<&Reach>| matches!(reach, Some(Reach::Online));
    phone.until_laptop_listed(online).await;
    first.abort();
    phone.until_laptop_listed(|reach| !online(reach)).await;

    let tool = Change::Put(Box::new(repository("tool", "tool")));
    send(&view, 2, vec![tool]);
    send(
        &view,
        3,
        vec![Change::Put(Box::new(repository("app", "renamed")))],
    );
    let mut batches = member.view_batches.subscribe();
    let kept = batches.wait_for(|batches| batches.kept().count() == 2);
    guard("the member to keep both batches", kept)
        .await
        .unwrap();
    let second = push_to(&hub, &member, &daemon);
    phone.until_laptop_listed(online).await;

    let freshness = phone.session.freshness(Some(&laptop()));
    assert_eq!(
        (phone.app_name().as_deref(), freshness),
        (Some("renamed"), Some(Freshness::Current))
    );
    second.abort();
    counts(&hub, &laptop(), false).await;
    keeping.abort();
}

/// When the hub's rows last held the laptop's view.
fn laptop_current_at(hub: &Hub) -> Option<UnixTime> {
    rows::source(&hub.store.state(), &laptop()).and_then(|source| source.current_at)
}

/// Record that the hub's rows last held the laptop's view `at`.
async fn laptop_current(hub: &Hub, at: UnixTime) {
    let marked = hub.store.write(move |tx| {
        crate::replica::rows::mark_current(tx, &laptop(), at);
        Ok(())
    });
    marked.await.unwrap();
}

fn away_since(wanted: UnixTime) -> impl Fn(Option<&Reach>) -> bool {
    move |reach| matches!(reach, Some(Reach::Away { since }) if *since == wanted)
}

#[tokio::test]
async fn a_follower_is_listed_a_machine_away_since_the_rows_last_held_its_view() {
    let root = tempfile::tempdir().unwrap();
    let hub = stand_in::hub(&root, Default::default()).await;
    let recorded = hub.store.write(|tx| {
        record_machine(tx, "laptop", &key(2))?;
        record_machine(tx, "phone", &key(3))
    });
    recorded.await.unwrap();
    let view = LogId::generate();
    hub.take_delivery(snapshot(&view, 1, Vec::new()))
        .await
        .unwrap();
    let earlier = UnixTime::from_seconds(1);
    laptop_current(&hub, earlier).await;
    let mut phone = Follower::following(&hub, "phone").await;
    phone.until_laptop_listed(away_since(earlier)).await;

    let _link = hub.links.register(&laptop(), "laptop").unwrap();
    hub.mark_pushers_current().await.unwrap();
    assert_eq!(laptop_current_at(&hub), Some(earlier));

    let mut pushing = hub.pushing(laptop());
    pushing.take(snapshot(&view, 1, Vec::new())).await.unwrap();
    (phone.until_laptop_listed(|reach| matches!(reach, Some(Reach::Online)))).await;
    laptop_current(&hub, earlier).await;
    hub.mark_pushers_current().await.unwrap();
    let ticked = laptop_current_at(&hub).unwrap();
    assert!(ticked > earlier, "{ticked:?}");

    laptop_current(&hub, earlier).await;
    pushing.end().await;
    let ended = laptop_current_at(&hub).unwrap();
    assert!(ended > earlier, "{ended:?}");
    phone.until_laptop_listed(away_since(ended)).await;
}

#[tokio::test]
async fn a_tick_after_a_machine_left_keeps_no_rows_of_it() {
    let root = tempfile::tempdir().unwrap();
    let hub = stand_in::hub(&root, Default::default()).await;
    let recorded = hub.store.write(|tx| record_machine(tx, "laptop", &key(2)));
    recorded.await.unwrap();
    let mut pushing = hub.pushing(laptop());
    let view = LogId::generate();
    pushing.take(snapshot(&view, 1, Vec::new())).await.unwrap();
    hub.revoke_member("laptop", None).await.unwrap();
    hub.mark_pushers_current().await.unwrap();
    pushing.end().await;
    assert_eq!(rows::source(&hub.store.state(), &laptop()), None);
}

#[tokio::test]
async fn a_follower_catches_up_once_an_unreadable_machine_without_records_pushes_again() {
    let root = tempfile::tempdir().unwrap();
    let hub = stand_in::hub(&root, Default::default()).await;
    let recorded = hub.store.write(|tx| {
        record_machine(tx, "laptop", &key(2))?;
        record_machine(tx, "phone", &key(3))
    });
    recorded.await.unwrap();
    let empty = || snapshot(&LogId::generate(), 1, Vec::new());
    hub.take_delivery(empty()).await.unwrap();
    let aged = hub.store.write(|tx| {
        age_rows(tx, &[laptop()]);
        Ok(())
    });
    aged.await.unwrap();
    let mut phone = Follower::following(&hub, "phone").await;
    let unreadable = async {
        while phone.unreadable.is_empty() {
            phone.take_next().await;
        }
    };
    guard("the answer that the laptop is unreadable", unreadable).await;
    assert_eq!(phone.unreadable, [laptop()]);
    assert_eq!(phone.session.freshness(Some(&laptop())), None);

    hub.take_delivery(empty()).await.unwrap();

    let caught_up = async {
        while phone.session.freshness(Some(&laptop())).is_none() {
            phone.take_next().await;
        }
    };
    guard("the laptop's snapshot", caught_up).await;
}

#[tokio::test]
async fn a_follower_hears_of_a_machine_that_joins() {
    let root = tempfile::tempdir().unwrap();
    let hub = stand_in::hub(&root, Default::default()).await;
    let recorded = hub.store.write(|tx| record_machine(tx, "phone", &key(3)));
    recorded.await.unwrap();
    let mut phone = Follower::following(&hub, "phone").await;
    phone.until_first_listing().await;
    let key = PublicKey::try_from([4; 32].as_slice()).unwrap();
    let joining = Joining {
        name: "desk".to_owned(),
        key,
    };
    let desk = hub.join_member(&joining).await.unwrap().id;
    let away = |reach: Option<&Reach>| matches!(reach, Some(Reach::Away { .. }));
    phone.until_listed(&desk, away).await;
}

#[tokio::test]
async fn the_presence_loop_records_that_the_rows_hold_a_pushing_machine_s_view() {
    let root = tempfile::tempdir().unwrap();
    let config = shoal_core::config::Config::from_toml("[machine.hub]\nenabled=true").unwrap();
    let hub = stand_in::hub(&root, config).await;
    let recorded = hub.store.write(|tx| record_machine(tx, "laptop", &key(2)));
    recorded.await.unwrap();
    let mut pushing = hub.pushing(laptop());
    let view = LogId::generate();
    pushing.take(snapshot(&view, 1, Vec::new())).await.unwrap();
    let earlier = UnixTime::from_seconds(1);
    laptop_current(&hub, earlier).await;
    let marking = tokio::spawn({
        let hub = hub.clone();
        let daemon = stand_in::StandIn::default();
        async move { hub.keep_marking_presence(&daemon).await }
    });
    let ticked = async {
        while laptop_current_at(&hub) == Some(earlier) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    guard("the hub's next presence mark", ticked).await;
    marking.abort();
    pushing.end().await;
}
