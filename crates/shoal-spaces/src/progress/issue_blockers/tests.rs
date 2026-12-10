use std::collections::BTreeSet;

use shoal_forge_types::items::{
    dependency::{BlockerChange, Recorded, Unrecordable},
    link::LinkKind,
    reference::ItemRef,
};
use shoal_protocol::progress::{
    DependencyState, RecordedBlocker, Recording, SectionState, ShoalOnly,
};

use super::*;
use crate::follow_ups::FollowUp;
use crate::progress::blockers::Stored;
use crate::progress::dependencies::Pair;
use crate::state::BlockerKind;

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

fn dependency_of(number: u64, state: DependencyState) -> Recording {
    Recording::Dependency {
        issue: issue(number),
        state,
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

fn recordings(plan: &Plan) -> Vec<Option<Recording>> {
    (plan.blockers.iter())
        .map(|stored| stored.blocker.recorded.clone())
        .collect()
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
fn taking_over_leaves_a_dependency_shoal_wrote_on_the_forge() {
    let before = plan(vec![
        blocker(&issue(12), dependency_of(42, DependencyState::Written)),
        blocker(&issue(13), dependency_of(42, DependencyState::Written)),
    ]);
    let after = before.taken_over(&Pair::of(&issue(42), &issue(12)));
    assert_eq!(
        recordings(&after),
        [
            Some(dependency_of(42, DependencyState::Existing)),
            Some(dependency_of(42, DependencyState::Written)),
        ]
    );
}

#[test]
fn taking_over_leaves_a_dependency_still_being_written() {
    let before = plan(vec![blocker(
        &issue(12),
        dependency_of(42, DependencyState::Writing),
    )]);
    let after = before.clone().taken_over(&Pair::of(&issue(42), &issue(12)));
    assert_eq!(after, before);
}

#[test]
fn removing_a_blocker_lifts_the_space_blockers_it_records() {
    let kept = blocker(&issue(14), dependency_of(42, DependencyState::Written));
    let before = plan(vec![
        blocker(&issue(12), dependency_of(42, DependencyState::Written)),
        kept.clone(),
    ]);
    let (after, lifted) = before.lifted_from(&issue(42), &issue(12));
    assert_eq!(after.space_blockers(), [kept]);
    let targets: Vec<_> = lifted.iter().map(|event| &event.blocker.target).collect();
    assert_eq!(targets, [issue(12).url()]);
    let how = lifted[0].cleared.as_deref().unwrap_or_default();
    assert!(how.contains("#42"), "{how}");
}

#[test]
fn removing_a_blocker_lifts_one_its_line_records() {
    let before = plan(vec![blocker(&pull(13), line_of(42))]);
    let (after, lifted) = before.lifted_from(&issue(42), &pull(13));
    assert!(after.blockers.is_empty());
    assert_eq!(lifted.len(), 1);
}

#[test]
fn removing_a_blocker_leaves_those_of_another_issue_or_kept_in_shoal() {
    let shoal_only = Recording::ShoalOnly {
        reason: ShoalOnly::Unassigned,
    };
    let before = plan(vec![
        blocker(&issue(12), dependency_of(43, DependencyState::Written)),
        blocker(&issue(12), shoal_only),
    ]);
    let (after, lifted) = before.clone().lifted_from(&issue(42), &issue(12));
    assert_eq!(after, before);
    assert!(lifted.is_empty());
}

#[test]
fn adding_hands_a_space_s_dependency_to_the_issue() -> anyhow::Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED)?;
    let id = shoal_ids::space_ids::SpaceId::from("space");
    let pair = Pair::of(&issue(42), &issue(12));
    let written = plan(vec![blocker(
        &issue(12),
        dependency_of(42, DependencyState::Written),
    )]);
    rows::write(db, &id, &written, UnixTime::EPOCH);
    dependencies::queue_removals(db, &BTreeSet::from([pair.clone()]));
    let _ = record_added(
        db,
        &issue(42),
        &issue(12),
        &BlockerChange::Existing,
        UnixTime::EPOCH,
    )?;
    let (after, _) = rows::stored(&db.state(), &id).unwrap();
    assert_eq!(
        recordings(&after),
        [Some(dependency_of(42, DependencyState::Existing))]
    );
    assert!(dependencies::queued_removals(&db.state()).is_empty());
    assert!(lines::all(&db.state()).is_empty());
    Ok(())
}

#[test]
fn adding_a_line_lists_it_for_the_issue() -> anyhow::Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED)?;
    let line = BlockerChange::Line {
        reason: Unrecordable::Kind(LinkKind::Pr),
    };
    let follow_ups = record_added(db, &issue(42), &pull(13), &line, UnixTime::EPOCH)?;
    assert_eq!(follow_ups, FollowUps::call(FollowUp::WriteSections));
    let listed = lines::all(&db.state());
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].blocker, pull(13));
    let queued = crate::progress::blocker_sections::queue::all(&db.state());
    assert_eq!(queued, [issue(42).url(), pull(13).url()]);
    Ok(())
}

#[test]
fn removing_drops_the_line_and_lifts_the_space_s_blocker() -> anyhow::Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED)?;
    let id = shoal_ids::space_ids::SpaceId::from("space");
    rows::write(
        db,
        &id,
        &plan(vec![blocker(&pull(13), line_of(42))]),
        UnixTime::EPOCH,
    );
    let _ = lines::add(db, &issue(42), &pull(13));
    let removed = record_removed(db, &issue(42), &pull(13), false, UnixTime::EPOCH)?;
    assert!(removed.line);
    let lifted: Vec<_> = removed
        .cleared
        .iter()
        .map(|cleared| &cleared.space)
        .collect();
    assert_eq!(lifted, [&id]);
    assert!(lines::all(&db.state()).is_empty());
    let (after, _) = rows::stored(&db.state(), &id).unwrap();
    assert!(after.blockers.is_empty());
    Ok(())
}

#[test]
fn removing_what_nothing_records_removes_no_line() -> anyhow::Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED)?;
    let removed = record_removed(db, &issue(42), &issue(12), false, UnixTime::EPOCH)?;
    assert!(!removed.line);
    assert!(removed.cleared.is_empty());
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
