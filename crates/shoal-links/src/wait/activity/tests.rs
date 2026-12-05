use shoal_forge_types::updates::UpdateKind;
use shoal_store::test_support::{migrated_with, seeds, write};

use super::*;
use crate::{stand_in::StandInRecords, wait::changes::queue_update};

const ISSUE: &str = "https://forge.example/team/repo/issues/3";

/// The follow-ups of recording a poll of issue 3, for `delivery`, on the
/// cursor of a workspace that links it and holds an update for it.
fn record_for(delivery: Delivery) -> FollowUps {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = &write(&mut db).unwrap();
    let id = SpaceId::from("workspace");
    seeds::ready_workspace(tx, "repo", id.as_str(), "fix").unwrap();
    crate::issue::details::link(tx, &id, ISSUE).unwrap();
    drop(queue_update(tx, &id, conflict()).unwrap());
    let poll = Poll {
        selection: Selection::default(),
        report: BranchReport::Conflicts,
        observed_at: UnixTime::now(),
        taken: HashMap::new(),
        delivery,
        merges: None,
        stale: Vec::new(),
    };
    let observations = vec![(ISSUE.to_owned(), Snapshot::default())];
    let records = StandInRecords::default();
    let agents = OwnAgents::default();
    let (updates, follow_ups) =
        record_observations(&records, tx, &id, observations, &poll, &agents).unwrap();
    assert_eq!(updates.len(), 1, "{updates:?}");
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
