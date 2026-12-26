use shoal_store::test_support::migrated_with;

use super::*;
use crate::{
    daemon::{BaseMove, BaseRecords},
    stand_in::StandInRecords,
};

struct Bases {
    moved: bool,
}

impl BaseRecords for Bases {
    fn change_base(&self, _: &Write<'_>, _: &SpaceId, _: &BaseMove<'_>) -> Result<bool> {
        Ok(!self.moved)
    }
}

fn restack(moved: bool, tell: Tell) -> FollowUps {
    let records = StandInRecords {
        bases: Box::new(Bases { moved }),
        alerts: Box::new(crate::stand_in::alerts::KeptAlerts::default()),
        ..StandInRecords::default()
    };
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    let stacked = Stacked {
        id: SpaceId::from("stacked"),
        base: SpaceId::from("base"),
        new_base: None,
        target: "refs/remotes/origin/main".into(),
        merged_head: "abc".into(),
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

#[test]
fn a_restack_compares_with_the_branch_its_rebase_names() {
    let release = BranchName::from("release");
    let compared = [Onto::Remote, Onto::Local, Onto::Held].map(|onto| comparison(onto, &release));
    assert_eq!(
        compared,
        [
            "refs/remotes/origin/release",
            "refs/heads/release",
            "refs/heads/release"
        ]
    );
}
