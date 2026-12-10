use shoal_forge_types::items::{
    dependency::{BlockerChange, Recorded, Unrecordable},
    link::LinkKind,
    reference::ItemRef,
};
use shoal_protocol::progress::{RecordedBlocker, Recording, SectionState};

use super::*;
use crate::follow_ups::FollowUp;
use crate::progress::Plan;
use crate::progress::blockers::Stored;
use crate::progress::rows;
use crate::state::BlockerKind;
use crate::time::UnixTime;

const REPO: &str = "https://forge.example/team/app";

fn issue(number: u64) -> ItemRef {
    format!("{REPO}/issues/{number}").parse().unwrap()
}

fn pull(number: u64) -> ItemRef {
    format!("{REPO}/pulls/{number}").parse().unwrap()
}

/// A blocker of the space on `blocker`, recorded as `recorded`.
fn blocker(blocker: &ItemRef, recorded: Recording) -> RecordedBlocker {
    RecordedBlocker {
        kind: BlockerKind::Issue,
        target: blocker.url().to_owned(),
        name: blocker.url().to_owned(),
        reason: "Needs the fix".into(),
        lookup_failed: None,
        recorded: Some(recorded),
    }
}

fn line_of(number: u64) -> Recording {
    Recording::Section {
        issue: issue(number),
        state: SectionState::Listed,
    }
}

fn plan(blockers: Vec<RecordedBlocker>) -> Plan {
    let mut plan = Plan::default();
    for blocker in blockers {
        let item = Stored::item_of(&blocker);
        plan = plan.with_blocker(blocker, item, None).unwrap().0;
    }
    plan
}

#[test]
fn an_issue_cannot_block_itself() {
    let error = check(&issue(42), [&issue(12), &issue(42)]).unwrap_err();
    assert!(error.to_string().contains("#42"), "{error}");
}

#[test]
fn a_ci_run_blocks_no_issue() {
    let run: ItemRef = format!("{REPO}/actions/runs/7").parse().unwrap();
    assert!(check(&issue(42), [&run]).is_err());
}

#[test]
fn issues_and_prs_block_another_issue() {
    check(&issue(42), [&issue(12), &pull(13)]).unwrap();
}

#[test]
fn the_forge_s_answer_decides_dependency_or_line() {
    assert_eq!(added(Ok(Recorded::Added)), BlockerChange::Dependency);
    assert_eq!(added(Ok(Recorded::Existing)), BlockerChange::Existing);
    let reason = Unrecordable::Kind(LinkKind::Pr);
    assert_eq!(added(Err(reason)), BlockerChange::Line { reason });
}

#[test]
fn adding_a_line_lists_it_for_the_issue() -> anyhow::Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED)?;
    let line = BlockerChange::Line {
        reason: Unrecordable::Kind(LinkKind::Pr),
    };
    let follow_ups = record_added(db, &issue(42), &pull(13), &line);
    assert_eq!(follow_ups, FollowUps::call(FollowUp::WriteSections));
    let listed = lines::all(&db.state());
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].blocker, pull(13));
    let queued = crate::progress::blocker_sections::queue::all(&db.state());
    assert_eq!(queued, [issue(42).url(), pull(13).url()]);
    Ok(())
}

#[test]
fn removing_drops_the_line_and_leaves_the_space_s_blocker() -> anyhow::Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED)?;
    let id = shoal_ids::space_ids::SpaceId::from("space");
    let blocked = plan(vec![blocker(&pull(13), line_of(42))]);
    rows::write(db, &id, &blocked, UnixTime::EPOCH);
    let _ = lines::add(db, &issue(42), &pull(13));
    let removed = record_removed(db, &issue(42), &pull(13), false);
    assert!(removed.line);
    assert!(lines::all(&db.state()).is_empty());
    let (after, _) = rows::stored(&db.state(), &id).unwrap();
    assert_eq!(after, blocked);
    Ok(())
}

#[test]
fn removing_what_nothing_records_removes_no_line() -> anyhow::Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED)?;
    let removed = record_removed(db, &issue(42), &issue(12), false);
    assert!(!removed.line);
    Ok(())
}

#[test]
fn removing_an_issue_s_line_wakes_the_section_writer() -> anyhow::Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED)?;
    let _ = lines::add(db, &issue(42), &pull(13));
    let removed = lines::remove(db, &issue(42), &pull(13));
    assert_eq!(removed, Some(FollowUps::call(FollowUp::WriteSections)));
    assert_eq!(lines::remove(db, &issue(42), &pull(13)), None);
    Ok(())
}
