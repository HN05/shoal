use rusqlite::Connection;
use shoal_store::test_support::migrated_with;

use super::*;
use crate::{
    daemon::{AlertRecords, BaseRecords},
    stand_in::StandInRecords,
};

/// Bases whose change finds the workspace still on its old base, unless
/// another change `moved` it first.
struct Bases {
    moved: bool,
}

impl BaseRecords for Bases {
    fn builds_on(&self, _: &Connection, _: &SpaceId, _: &SpaceId) -> Result<bool> {
        Ok(false)
    }

    fn change_base(
        &self,
        _: &Write<'_>,
        _: &SpaceId,
        _: &SpaceId,
        _: Option<&SpaceId>,
        _: EventCause,
    ) -> Result<bool> {
        Ok(!self.moved)
    }
}

/// Alerts that take every queued alert.
struct Alerts;

impl AlertRecords for Alerts {
    fn queue_alert_in(&self, _: &Write<'_>, _: &SpaceId, _: &NewAlert) -> Result<()> {
        Ok(())
    }
}

/// The follow-ups of restacking a workspace as `tell` says, whose base
/// another change `moved` first or not.
fn restack(moved: bool, tell: Tell) -> FollowUps {
    let records = StandInRecords {
        bases: Box::new(Bases { moved }),
        alerts: Box::new(Alerts),
        ..StandInRecords::default()
    };
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    let stacked = Stacked {
        id: SpaceId::from("stacked"),
        base: SpaceId::from("base"),
        new_base: None,
        cause: EventCause::Pr,
    };
    record_restack(&records, tx, &stacked, tell).unwrap()
}

fn told(message: Option<&str>, updates: Vec<Update>) -> Tell {
    Tell {
        updates,
        message: message.map(str::to_owned),
        retargeted: Vec::new(),
    }
}

fn base_merged() -> Update {
    Update {
        url: "https://forge.example/team/repo/pulls/2".into(),
        kind: UpdateKind::BaseMerged,
        message: "Base workspace base merged into main.".into(),
        delivery: "delivery".into(),
        check: None,
        workspace: None,
    }
}

#[test]
fn a_restack_that_queues_a_message_wakes_the_waits_for_messages() {
    let follow_ups = restack(false, told(Some("Rebase onto main"), Vec::new()));
    assert_eq!(follow_ups, FollowUps::wake(Wake::Messages));
}

#[test]
fn a_restack_that_queues_updates_wakes_the_watches() {
    let follow_ups = restack(false, told(None, vec![base_merged()]));
    assert_eq!(follow_ups, FollowUps::wake(Wake::ItemUpdates));
}

#[test]
fn a_restack_whose_base_moved_first_follows_up_with_nothing() {
    let follow_ups = restack(true, told(Some("Rebase onto main"), Vec::new()));
    assert_eq!(follow_ups, FollowUps::default());
}
