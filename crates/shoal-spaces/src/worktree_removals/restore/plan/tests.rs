use shoal_store::test_support::{migrated_with, seeds, write_with};

use super::*;
use crate::model::Access;

fn removed(worker: &str, accesses: &[(&str, Access, bool)]) -> RemovedWorktree {
    let accesses: Vec<_> = (accesses.iter())
        .map(|(space, access, hold)| {
            let hold = hold.then(|| serde_json::json!({}));
            serde_json::json!({"space_id": space, "access": access, "hold": hold})
        })
        .collect();
    serde_json::from_value(serde_json::json!({
        "worktree_id": "gone", "number": 12, "repository_id": "repo", "checkpoint": 3,
        "branch": "topic", "accesses": accesses,
        "worker": {"space_id": worker}, "removed_at": 20, "expires_at": 200,
    }))
    .unwrap()
}

fn kept(space: &str, access: Access, hold: bool) -> KeptAccess {
    KeptAccess {
        space_id: SpaceId::from(space.to_owned()),
        access,
        hold: hold.then(crate::model::WorktreeHold::default),
    }
}

fn planned(
    chats: &[&str],
    removed: &RemovedWorktree,
    caller: Option<&str>,
    agentless: bool,
) -> Result<Plan> {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write_with(&mut db, crate::migrations::TESTED).unwrap();
    for chat in chats {
        seeds::bare_space(&tx, &SpaceId::from((*chat).to_owned())).unwrap();
    }
    let caller = caller.map(|caller| SpaceId::from(caller.to_owned()));
    plan(&tx.state(), removed, caller.as_ref(), agentless)
}

#[test]
fn an_agentless_worker_works_there_again() {
    let removed = removed(
        "worker",
        &[
            ("worker", Access::Write, true),
            ("reader", Access::Read, false),
        ],
    );

    let plan = planned(&["worker", "reader"], &removed, Some("reader"), true).unwrap();

    assert_eq!(plan.opener, Opener::Worker(removed.worker.clone().unwrap()));
}

#[test]
fn a_worker_with_a_saved_agent_holds_the_worktree_it_opens() {
    let removed = removed(
        "worker",
        &[
            ("worker", Access::Write, true),
            ("reader", Access::Read, false),
        ],
    );

    let plan = planned(&["worker", "reader"], &removed, Some("reader"), false).unwrap();

    assert_eq!(
        plan.opener,
        Opener::Holder(kept("worker", Access::Write, true))
    );
}

#[test]
fn the_caller_s_space_opens_the_worktree_it_held() {
    let removed = removed(
        "worker",
        &[
            ("worker", Access::Write, true),
            ("first", Access::Write, true),
            ("second", Access::Write, true),
        ],
    );

    let plan = planned(&["first", "second"], &removed, Some("second"), true).unwrap();

    assert_eq!(
        plan.opener,
        Opener::Holder(kept("second", Access::Write, true))
    );
}

#[test]
fn a_restore_with_only_readers_left_is_refused() {
    let removed = removed(
        "worker",
        &[
            ("worker", Access::Write, true),
            ("reader", Access::Read, false),
        ],
    );

    let refused = planned(&["reader"], &removed, Some("reader"), true).unwrap_err();

    assert!(refused.to_string().contains("held"), "{refused:#}");
}

#[test]
fn a_restore_without_spaces_left_is_refused() {
    let removed = removed("worker", &[("worker", Access::Write, true)]);

    let refused = planned(&[], &removed, None, true).unwrap_err();

    assert!(refused.to_string().contains("w12"), "{refused:#}");
}
