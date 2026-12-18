use shoal_forge_types::updates::UpdateKind;
use shoal_store::test_support::{migrated_with, seeds, write_with};

use super::*;

mod delivered;
use crate::{stand_in::StandInRecords, wait::changes::queue_update};

const ISSUE: &str = "https://forge.example/team/repo/issues/3";

/// What recording a poll of issue 3, for `delivery`, on the cursor of a
/// workspace that links it did, with an update for it `pending` or not.
fn record(delivery: Delivery, pending: bool) -> (Recorded, FollowUps) {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = &write_with(&mut db, crate::migrations::TESTED).unwrap();
    let id = SpaceId::from("workspace");
    seeds::ready_workspace(tx, "repo", id.as_str(), "fix").unwrap();
    crate::issue::details::link(tx, &id, ISSUE);
    if pending {
        drop(queue_update(tx, &id, conflict()).unwrap());
    }
    let poll = Poll {
        selection: Selection::default(),
        report: BranchReport::Conflicts,
        start: PollStart {
            at: UnixTime::now(),
            read: 0,
        },
        taken: HashMap::new(),
        delivery,
        merges: None,
        synced: HashMap::new(),
    };
    let observations = vec![(ISSUE.to_owned(), Snapshot::default())];
    let records = StandInRecords::default();
    let agents = OwnAgents::default();
    record_observations(&records, tx, &id, observations, &poll, &agents).unwrap()
}

/// The follow-ups of recording a poll of issue 3, for `delivery`, on a
/// cursor that holds an update for it.
fn record_for(delivery: Delivery) -> FollowUps {
    let (recorded, follow_ups) = record(delivery, true);
    assert_eq!(recorded.updates.len(), 1, "{:?}", recorded.updates);
    follow_ups
}

fn conflict() -> Update {
    Update {
        url: ISSUE.into(),
        kind: UpdateKind::MergeConflict,
        message: "conflicts with main".into(),
        delivery: "delivery".into(),
        check: None,
        workspace: None,
    }
}

#[test]
fn a_background_poll_wakes_the_watches_for_the_updates_it_queues() {
    let follow_ups = record_for(Delivery::Queued);
    assert_eq!(follow_ups, FollowUps::wake(Wake::ItemUpdates));
}

#[test]
fn a_waits_own_poll_wakes_no_watch() {
    assert_eq!(record_for(Delivery::Caller), FollowUps::default());
}

#[test]
fn a_cursor_takes_an_observation_only_when_no_update_is_pending() {
    let (recorded, _) = record(Delivery::Queued, true);
    assert!(recorded.applied.is_empty(), "{:?}", recorded.applied);
    let (recorded, _) = record(Delivery::Queued, false);
    assert_eq!(recorded.applied, [ISSUE]);
}

#[test]
fn a_poll_names_its_own_reads_by_its_start_and_taken_ones_by_when_they_began() {
    let (own, taken) = ("own".to_owned(), "taken".to_owned());
    let start = PollStart {
        at: UnixTime::from_seconds(20),
        read: 7,
    };
    let began = UnixTime::from_seconds(10);
    let poll = Poll {
        selection: Selection::default(),
        report: BranchReport::Conflicts,
        start,
        taken: HashMap::from([(taken.clone(), began)]),
        delivery: Delivery::Caller,
        merges: None,
        synced: HashMap::new(),
    };
    assert_eq!(
        poll.reads(&[own.clone(), taken.clone()]),
        [
            (own, CursorRead::Own(start)),
            (taken, CursorRead::Taken(began))
        ]
    );
}
