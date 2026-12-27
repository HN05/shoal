use std::sync::Arc;

use shoal_ids::repository_ids::RepositoryNumber;
use shoal_protocol::model::Repository;
use shoal_store::test_support::seeds;

use super::*;
use crate::records::tests as samples;
use crate::records::{Heard, What};
use crate::stand_in::{Fixture, path};

const REMOVED: UnixTime = UnixTime::from_seconds(5);
const ARRIVED: UnixTime = UnixTime::from_seconds(9);

pub(crate) fn kept() -> Vec<KeptWatches> {
    let watches = samples::watches().into_iter().map(|watch| KeptWatch {
        members: (samples::members().into_iter())
            .filter(|stored| stored.watch == watch.id)
            .map(|stored| stored.member)
            .collect(),
        watch,
    });
    let [told, untold] = <[StoredDelivery; 2]>::try_from(samples::deliveries()).unwrap();
    vec![
        KeptWatches {
            space: told.owner.clone(),
            reopened: false,
            watches: watches.collect(),
            changes: samples::changes(),
            delivery: told,
        },
        KeptWatches {
            space: untold.owner.clone(),
            reopened: true,
            watches: Vec::new(),
            changes: Vec::new(),
            delivery: untold,
        },
    ]
}

async fn removed(fixture: &Fixture) {
    fixture.remove(5).await;
    assert!(fixture.listed().await.is_empty());
}

async fn reopened(fixture: &Fixture) {
    fixture.reopen().await;
    assert!(fixture.listed().await.is_empty());
}

async fn restored(fixture: &Fixture) {
    reopened(fixture).await;
    fixture.give_back().await;
}

fn packed(fixture: &Fixture) -> Option<PackedWatches> {
    pack(&fixture.watches.store.state(), &fixture.owner, REMOVED).unwrap()
}

/// Another machine that restores the space of `fixture` from its package,
/// and sees the same entities.
async fn arrived(fixture: &Fixture) -> Fixture {
    let mut there = Fixture::new().await;
    there.world = Arc::clone(&fixture.world);
    arrived_at(there, fixture).await
}

async fn arrived_at(there: Fixture, fixture: &Fixture) -> Fixture {
    let packed = packed(fixture).unwrap();
    let owner = there.owner.clone();
    (there.watches.store)
        .write(move |tx| {
            seeds::forget_space(tx, &owner)?;
            seeds::removal_record(tx, &owner, None);
            unpack(tx, &owner, packed, ARRIVED)
        })
        .await
        .unwrap();
    restored(&there).await;
    there
}

async fn watching_three() -> Fixture {
    let fixture = Fixture::new().await;
    let world = &fixture.world;
    world.add("three", "s3", &[]);
    world.reach("s", &["three"]);
    fixture.save("s").await;
    fixture.look().await;
    fixture
}

const CAUGHT_UP: &str = "s3 \"three\":\n  linked: pr1\n  linked: pr2";

fn assert_one_catch_up(told: &[String]) {
    let [message] = told else {
        panic!("one catch-up: {told:?}");
    };
    assert!(
        message.starts_with("What your saved watches saw"),
        "{message}"
    );
    assert!(message.contains(CAUGHT_UP), "{message}");
}

#[tokio::test]
async fn a_restored_space_catches_up_on_what_it_had_not_read() {
    let mut fixture = watching_three().await;
    fixture.world.event("three", "linked: pr1");
    fixture.look().await;
    assert_eq!(fixture.unread().len(), 1);

    removed(&fixture).await;
    fixture.world.event("three", "linked: pr2");
    fixture.restart().await;
    restored(&fixture).await;
    assert_one_catch_up(&fixture.told().await);
    assert_eq!(fixture.told().await, [""; 0]);
}

#[tokio::test]
async fn a_restore_cut_short_gives_the_watches_back_at_the_next_start() {
    let mut fixture = watching_three().await;
    fixture.world.event("three", "linked: pr1");
    removed(&fixture).await;
    reopened(&fixture).await;
    fixture.world.event("three", "linked: pr2");
    fixture.restart().await;
    fixture.watches.finish_restores().await.unwrap();
    assert_one_catch_up(&fixture.told().await);
}

#[tokio::test]
async fn a_space_removed_again_before_its_restore_ends_keeps_its_watches() {
    let fixture = watching_three().await;
    removed(&fixture).await;
    reopened(&fixture).await;
    removed(&fixture).await;
    fixture.watches.finish_restores().await.unwrap();
    assert!(packed(&fixture).is_some(), "the removal record keeps them");
    restored(&fixture).await;
    assert_eq!(fixture.listed().await.len(), 1);
}

#[tokio::test]
async fn a_space_that_never_came_back_leaves_no_watches() {
    let fixture = watching_three().await;
    removed(&fixture).await;
    reopened(&fixture).await;
    let owner = fixture.owner.clone();
    (fixture.watches.store)
        .write(move |tx| seeds::forget_space(tx, &owner))
        .await
        .unwrap();
    fixture.watches.finish_restores().await.unwrap();
    assert!(packed(&fixture).is_none());
}

#[tokio::test]
async fn a_restored_space_hears_nothing_again() {
    let fixture = watching_three().await;
    fixture.world.event("three", "linked: pr1");
    assert_eq!(fixture.told().await.len(), 1);
    removed(&fixture).await;
    restored(&fixture).await;
    assert_eq!(fixture.told().await, [""; 0]);
}

#[tokio::test]
async fn the_kept_watches_go_with_the_removal_record() {
    let fixture = watching_three().await;
    removed(&fixture).await;
    assert!(packed(&fixture).is_some());
    let owner = fixture.owner.clone();
    (fixture.watches.store)
        .write(move |tx| {
            seeds::forget_removal_record(tx, &owner);
            Ok(())
        })
        .await
        .unwrap();
    assert!(packed(&fixture).is_none());
}

#[tokio::test]
async fn a_package_takes_the_watches_of_a_live_or_a_removed_space_along() {
    for remove_first in [false, true] {
        let fixture = watching_three().await;
        fixture.world.event("three", "linked: pr1");
        fixture.look().await;
        if remove_first {
            removed(&fixture).await;
        }
        let there = arrived(&fixture).await;
        fixture.world.event("three", "linked: pr2");
        assert_one_catch_up(&there.told().await);
    }
}

#[tokio::test]
async fn a_package_leaves_out_what_the_space_read() {
    let fixture = watching_three().await;
    fixture.world.event("three", "linked: pr1");
    assert_eq!(fixture.told().await.len(), 1);
    let there = arrived(&fixture).await;
    assert_eq!(there.told().await, [""; 0]);
}

#[tokio::test]
async fn a_space_without_watches_packs_none() {
    let fixture = Fixture::new().await;
    assert!(packed(&fixture).is_none());
    removed(&fixture).await;
    assert!(packed(&fixture).is_none());
}

fn watch(text: &str, root: Identity) -> KeptWatch {
    let watch = StoredWatch {
        path: path(text),
        root: Some(root.clone()),
        ..samples::watches().remove(0)
    };
    let member = Member {
        identity: root,
        selector: text.parse().unwrap(),
        ..samples::members().remove(0).member
    };
    KeptWatch {
        watch,
        members: vec![member],
    }
}

fn arrives(watch: KeptWatch, here: Option<&str>) -> KeptWatches {
    let kept = KeptWatches {
        watches: vec![watch],
        changes: Vec::new(),
        ..kept().remove(0)
    };
    kept.arrived(|_| here.map(RepositoryId::from), ARRIVED)
}

#[test]
fn a_watch_of_what_only_its_old_machine_had_ends_as_its_space_moves() {
    let repository = Identity::Repository { id: "there".into() };
    for (path, root) in [("a7", Identity::Alert { seq: 4 }), ("r1", repository)] {
        let arrived = arrives(watch(path, root.clone()), None);
        assert!(arrived.watches.is_empty(), "{path}");
        let [change] = arrived.changes.as_slice() else {
            panic!("it says so once");
        };
        let removed = Heard {
            identity: root,
            selector: path.parse().unwrap(),
            name: Some("Named".into()),
            what: What::Removed,
            at: ARRIVED,
        };
        assert_eq!((&change.watch, &change.heard), (&None, &removed));
        assert_eq!(arrived.delivery.next, change.number + 1);
    }
}

#[test]
fn a_watch_follows_its_repository_as_its_space_moves() {
    let repository = |id: &str| Identity::Repository { id: id.into() };
    let arrived = arrives(watch("r1", repository("there")), Some("here"));
    let [kept] = arrived.watches.as_slice() else {
        panic!("it stays");
    };
    assert_eq!(kept.watch.root, Some(repository("here")));
    // What it saw goes by the identity the other machine gave it.
    assert!(!kept.watch.begun && kept.members.is_empty());
    assert!(arrived.changes.is_empty());
}

fn repository(id: &str, number: u32, origin: &str) -> Repository {
    Repository {
        origin: Some(origin.into()),
        number: RepositoryNumber::new(number),
        ..shoal_protocol::test_support::repository(id, format!("/{id}").as_ref())
    }
}

async fn register(fixture: &Fixture, repositories: Vec<Repository>) {
    (fixture.watches.store)
        .write(move |tx| (repositories.iter()).try_for_each(|it| seeds::repository(tx, it)))
        .await
        .unwrap();
}

#[tokio::test]
async fn a_package_finds_a_repository_by_its_origin_rather_than_its_number() {
    let (ours, other) = (
        "https://forge.example/team/ours",
        "https://forge.example/team/other",
    );
    let from = Fixture::new().await;
    register(&from, vec![repository("ours there", 1, ours)]).await;
    let owner = from.owner.clone();
    let root = Identity::Repository {
        id: "ours there".into(),
    };
    let watch = StoredWatch {
        owner,
        path: path("r1/pr"),
        ..watch("r1", root).watch
    };
    (from.watches.store)
        .write(move |tx| {
            records::put_watch(tx, watch);
            Ok(())
        })
        .await
        .unwrap();

    let there = Fixture::new().await;
    let here = vec![
        repository("other here", 1, other),
        repository("ours here", 2, "git@forge.example:team/ours.git"),
    ];
    register(&there, here).await;
    let there = arrived_at(there, &from).await;
    let state = there.watches.store.state();
    let roots: Vec<_> = (records::watches_of(&state, &there.owner).into_iter())
        .map(|watch| watch.root.clone())
        .collect();
    let ours = Identity::Repository {
        id: "ours here".into(),
    };
    assert_eq!(roots, [Some(ours)]);
}
