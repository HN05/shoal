use std::collections::{BTreeSet, HashMap};

use shoal_daemon_base::blockers::Lookups;
use shoal_forge_types::items::{
    dependency::{Dependency, Recorded, Unrecordable},
    link::LinkKind,
    reference::{ItemInput, ItemRef},
};
use shoal_protocol::progress::{
    DependencyState, PlanStep, ProgressChange, RecordedBlocker, Recording, ShoalOnly, StepState,
};

use super::*;
use crate::progress::blockers::{Named, Stored};

const ISSUES: &str = "https://forge.example/team/app/issues";

fn assigned(number: u64) -> ItemRef {
    format!("{ISSUES}/{number}").parse().unwrap()
}

fn written_on(number: u64, state: DependencyState) -> Option<Recording> {
    Some(Recording::Dependency {
        issue: assigned(number),
        state,
    })
}

fn blocker(number: u64, recorded: Option<Recording>) -> RecordedBlocker {
    let url = format!("{ISSUES}/{number}");
    RecordedBlocker {
        kind: BlockerKind::Issue,
        target: url.clone(),
        name: url,
        reason: "Needs the fix".into(),
        lookup_failed: None,
        recorded,
    }
}

fn pair(issue: u64, blocker: u64) -> Pair {
    Pair::read(format!("{ISSUES}/{issue}"), format!("{ISSUES}/{blocker}"))
}

/// The pair of `issue` and the item `blocker` names.
fn named(issue: &ItemRef, blocker: &str) -> Pair {
    Pair::of(issue, &blocker.parse().unwrap())
}

/// A plan with two steps, `blockers` on the space or the step numbered
/// from 1.
fn plan(blockers: Vec<(RecordedBlocker, Option<usize>)>) -> Plan {
    let step = |name: &str| PlanStep {
        name: name.into(),
        state: StepState::Pending,
        key: None,
    };
    let mut plan = Plan::default().changed(ProgressChange::Steps(vec![step("a"), step("b")]));
    for (blocker, step) in blockers {
        let item = Stored::item_of(&blocker);
        plan = plan.with_blocker(blocker, item, step).unwrap().0;
    }
    plan
}

fn states(plan: &Plan) -> Vec<Option<Recording>> {
    (plan.blockers.iter())
        .map(|stored| stored.blocker.recorded.clone())
        .collect()
}

#[test]
fn an_issue_or_pr_blocker_goes_on_the_one_assigned_issue() {
    let writing = written_on(42, DependencyState::Writing);
    for kind in [BlockerKind::Issue, BlockerKind::Pr] {
        assert_eq!(
            recording(kind, true, &[assigned(42)], None).unwrap(),
            writing
        );
    }
    for kind in [BlockerKind::Space, BlockerKind::CiRun] {
        assert_eq!(recording(kind, true, &[assigned(42)], None).unwrap(), None);
    }
}

#[test]
fn a_blocker_stays_in_shoal_without_the_setting_or_an_assigned_issue() {
    let shoal_only = |reason| Some(Recording::ShoalOnly { reason });
    assert_eq!(
        recording(BlockerKind::Issue, false, &[assigned(42)], None).unwrap(),
        shoal_only(ShoalOnly::Setting)
    );
    assert_eq!(
        recording(BlockerKind::Pr, true, &[], None).unwrap(),
        shoal_only(ShoalOnly::Unassigned)
    );
}

#[test]
fn several_assigned_issues_need_the_one_the_blocker_holds_back() {
    let issues = [assigned(42), assigned(43)];
    let refused = recording(BlockerKind::Issue, true, &issues, None).unwrap_err();
    let refused = format!("{refused:#}");
    assert!(
        refused.contains("--issue") && refused.contains("#42, #43"),
        "{refused}"
    );
    let chosen = |input: ItemInput| recording(BlockerKind::Issue, true, &issues, Some(&input));
    let writing = written_on(43, DependencyState::Writing);
    assert_eq!(chosen(ItemInput::Number(43)).unwrap(), writing);
    assert_eq!(chosen(ItemInput::Url(assigned(43))).unwrap(), writing);
    let other = format!("{:#}", chosen(ItemInput::Number(7)).unwrap_err());
    assert!(other.contains("--issue 7"), "{other}");
}

#[test]
fn a_new_blocker_waits_for_its_dependency() {
    let before = plan(Vec::new());
    let after = plan(vec![(
        blocker(12, written_on(42, DependencyState::Writing)),
        None,
    )]);
    let (_, settled) = after.clone().settled(&before, &BTreeSet::new());
    assert!(settled.writes);
    assert!(settled.removals.is_empty());
    // One that waited already is the blocker check's to write.
    let (_, settled) = after.clone().settled(&after, &BTreeSet::new());
    assert!(!settled.writes);
}

#[test]
fn removing_the_blocker_of_a_dependency_shoal_wrote_removes_it() {
    let before = plan(vec![
        (blocker(12, written_on(42, DependencyState::Written)), None),
        (blocker(13, written_on(42, DependencyState::Existing)), None),
    ]);
    let named = |number: u64| Named {
        kind: BlockerKind::Issue,
        names: vec![format!("{ISSUES}/{number}")],
    };
    let (after, _) = before.clone().without_blocker(&named(12), None).unwrap();
    let (_, settled) = after.settled(&before, &BTreeSet::new());
    assert_eq!(settled.removals, BTreeSet::from([pair(42, 12)]));
    // Shoal leaves one it did not write.
    let (after, _) = before.clone().without_blocker(&named(13), None).unwrap();
    let (_, settled) = after.settled(&before, &BTreeSet::new());
    assert!(settled.removals.is_empty(), "{settled:?}");
    // Every blocker goes once the work is done.
    let (after, _) = before.clone().unblocked();
    let (_, settled) = after.settled(&before, &BTreeSet::new());
    assert_eq!(settled.removals, BTreeSet::from([pair(42, 12)]));
}

#[test]
fn a_step_the_plan_drops_hands_its_dependency_to_a_blocker_that_ties_it() {
    let before = plan(vec![
        (
            blocker(12, written_on(42, DependencyState::Written)),
            Some(1),
        ),
        (
            blocker(12, written_on(42, DependencyState::Existing)),
            Some(2),
        ),
    ]);
    let after = before.clone().changed(ProgressChange::Steps(vec![PlanStep {
        name: "b".into(),
        state: StepState::Pending,
        key: None,
    }]));
    let (after, settled) = after.settled(&before, &BTreeSet::new());
    assert!(settled.removals.is_empty(), "{settled:?}");
    assert_eq!(states(&after), [written_on(42, DependencyState::Written)]);
}

#[test]
fn a_blocker_added_again_writes_before_it_takes_a_queued_removal_over() {
    let before = plan(Vec::new());
    let after = plan(vec![(
        blocker(12, written_on(42, DependencyState::Writing)),
        None,
    )]);
    let queued = BTreeSet::from([pair(42, 12)]);
    // The queued dependency may be one Shoal only tried to write.
    let (after, settled) = after.settled(&before, &queued);
    assert!(settled.kept.is_empty() && settled.writes, "{settled:?}");
    assert_eq!(states(&after), [written_on(42, DependencyState::Writing)]);
}

#[test]
fn another_kind_of_url_for_the_same_item_ties_the_same_dependency() {
    let issue = assigned(42);
    let pull = named(&issue, "https://forge.example/team/app/pulls/12");
    assert_eq!(pull, pair(42, 12));
    assert_ne!(pull, pair(42, 13));
}

#[test]
fn what_the_forge_said_settles_the_blockers_that_wait() {
    let writing = || written_on(42, DependencyState::Writing);
    let waiting = plan(vec![
        (blocker(12, writing()), None),
        (blocker(12, writing()), Some(1)),
        (blocker(13, writing()), None),
        (blocker(14, writing()), None),
    ]);
    let outcomes = HashMap::from([
        (pair(42, 12), Ok(Recorded::Added)),
        (pair(42, 13), Ok(Recorded::Existing)),
        (pair(42, 14), Err(Unrecordable::Kind(LinkKind::Pr))),
    ]);
    let (after, orphans) = waiting.written(&outcomes);
    assert!(orphans.is_empty(), "{orphans:?}");
    assert_eq!(
        states(&after),
        [
            written_on(42, DependencyState::Written),
            written_on(42, DependencyState::Existing),
            written_on(42, DependencyState::Existing),
            Some(Recording::ShoalOnly {
                reason: ShoalOnly::Refused(Unrecordable::Kind(LinkKind::Pr))
            }),
        ]
    );
}

#[test]
fn a_dependency_written_for_a_blocker_that_went_is_left_to_remove() {
    let outcomes = HashMap::from([(pair(42, 12), Ok(Recorded::Added))]);
    let (_, orphans) = plan(Vec::new()).written(&outcomes);
    assert_eq!(orphans, BTreeSet::from([pair(42, 12)]));
}

#[test]
fn a_dependency_removed_on_the_forge_lifts_its_blocker() {
    let blocked = plan(vec![
        (blocker(12, written_on(42, DependencyState::Written)), None),
        (
            blocker(13, written_on(42, DependencyState::Existing)),
            Some(1),
        ),
        (blocker(14, written_on(42, DependencyState::Writing)), None),
    ]);
    let removed = BTreeSet::from([pair(42, 12), pair(42, 13), pair(42, 14)]);
    let (after, events) = blocked.cleared(&Lookups::new(), &removed);
    // A dependency yet to be written was never there to remove.
    assert_eq!(states(&after), [written_on(42, DependencyState::Writing)]);
    let cleared: Vec<_> = (events.iter())
        .map(|event| (event.blocker.target.as_str(), event.cleared.as_deref()))
        .collect();
    let how = removed_on_forge(&assigned(42));
    assert!(how.contains("on the forge") && how.contains("#42"), "{how}");
    assert_eq!(
        cleared,
        [
            (pair(42, 12).blocker.as_str(), Some(how.as_str())),
            (pair(42, 13).blocker.as_str(), Some(how.as_str())),
        ]
    );
}

#[test]
fn a_queued_removal_another_blocker_tied_waits_for_it_to_go() {
    let before = plan(vec![(
        blocker(12, written_on(42, DependencyState::Existing)),
        None,
    )]);
    let queued = BTreeSet::from([pair(42, 12)]);
    // While the blocker stays, it takes the dependency over.
    let (kept, settled) = before.clone().settled(&before, &queued);
    assert_eq!(settled.kept, queued);
    assert_eq!(states(&kept), [written_on(42, DependencyState::Written)]);
    // Once it goes, the removal may go ahead.
    let (gone, _) = before.clone().unblocked();
    let (_, settled) = gone.settled(&before, &queued);
    assert!(
        settled.released && settled.removals.is_empty(),
        "{settled:?}"
    );
}

#[test]
fn a_listed_dependency_matches_its_blocker_by_repository_and_number() {
    let listed = |url: &str| Dependency {
        blocker: url.parse().unwrap(),
        open: true,
        id: None,
    };
    let stored: ItemRef = "https://github.com/team/app/issues/12".parse().unwrap();
    assert!(forge::blocks(
        &listed("https://github.com/Team/App/issues/12"),
        &stored
    ));
    assert!(forge::blocks(
        &listed("https://github.com/team/app/pull/12"),
        &stored
    ));
    assert!(!forge::blocks(
        &listed("https://github.com/team/app/issues/13"),
        &stored
    ));
    assert!(!forge::blocks(
        &listed("https://github.com/team/web/issues/12"),
        &stored
    ));
}

#[test]
fn a_pair_names_its_blocker_whatever_its_letter_case_and_its_issue_as_linked() {
    let issue: ItemRef = "https://github.com/Team/App/issues/42".parse().unwrap();
    let pair = named(&issue, "https://GitHub.com/TEAM/app/issues/12");
    assert_eq!(pair, named(&issue, "https://github.com/team/app/issues/12"));
    // Watches and claims name the issue as the space links it.
    assert_eq!(pair.issue, issue.url());
}

#[test]
fn a_started_removal_is_no_blockers_to_take_over() -> anyhow::Result<()> {
    use removals::Start;
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let db = &shoal_store::test_support::write(&mut db).unwrap();
    let id = shoal_ids::space_ids::SpaceId::from("space");
    let queued = BTreeSet::from([pair(42, 12)]);
    removals::queue(db, &queued)?;
    // A blocker that ties the dependency keeps it queued for itself.
    let tied = plan(vec![(
        blocker(12, written_on(42, DependencyState::Existing)),
        None,
    )]);
    crate::progress::rows::write(db, &id, &tied, crate::time::UnixTime::EPOCH)?;
    assert_eq!(removals::start(db, &pair(42, 12))?, Start::Tied);
    assert_eq!(removals::queued(db)?, queued);
    // Once none does, its removal starts, and no new blocker takes it.
    crate::progress::rows::write(db, &id, &plan(Vec::new()), crate::time::UnixTime::EPOCH)?;
    assert_eq!(removals::start(db, &pair(42, 12))?, Start::Removing);
    assert!(removals::queued(db)?.is_empty());
    removals::forget(db, &queued)?;
    assert_eq!(removals::start(db, &pair(42, 12))?, Start::Gone);
    Ok(())
}

#[test]
fn a_blocker_that_goes_while_its_dependency_is_written_abandons_it() {
    let before = plan(vec![(
        blocker(12, written_on(42, DependencyState::Writing)),
        None,
    )]);
    let (gone, _) = before.clone().unblocked();
    let (_, settled) = gone.settled(&before, &BTreeSet::new());
    assert_eq!(settled.abandoned, BTreeSet::from([pair(42, 12)]));
    let (_, settled) = before.clone().settled(&before, &BTreeSet::new());
    assert!(settled.abandoned.is_empty(), "{settled:?}");
}

#[test]
fn an_attempt_no_blocker_waits_for_is_queued_for_removal() -> anyhow::Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let db = &shoal_store::test_support::write(&mut db).unwrap();
    let id = shoal_ids::space_ids::SpaceId::from("space");
    let waiting = plan(vec![(
        blocker(12, written_on(42, DependencyState::Writing)),
        None,
    )]);
    crate::progress::rows::write(db, &id, &waiting, crate::time::UnixTime::EPOCH)?;
    writes::attempt(db, &pair(42, 12))?;
    writes::attempt(db, &pair(42, 13))?;
    assert_eq!(writes::orphans(db)?, BTreeSet::from([pair(42, 13)]));
    writes::abandon_orphan(db, &pair(42, 12))?;
    writes::abandon_orphan(db, &pair(42, 13))?;
    assert_eq!(removals::queued(db)?, BTreeSet::from([pair(42, 13)]));
    assert!(writes::attempted(db, &pair(42, 12))?);
    assert!(!writes::attempted(db, &pair(42, 13))?);
    Ok(())
}

#[test]
fn a_write_that_found_the_dependency_there_leaves_it_after_its_blocker_went() -> anyhow::Result<()>
{
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let db = &shoal_store::test_support::write(&mut db).unwrap();
    let (id, now) = (
        shoal_ids::space_ids::SpaceId::from("space"),
        crate::time::UnixTime::EPOCH,
    );
    let waiting = plan(vec![(
        blocker(12, written_on(42, DependencyState::Writing)),
        None,
    )]);
    crate::progress::rows::write(db, &id, &waiting, now)?;
    writes::attempt(db, &pair(42, 12))?;
    // The blocker goes while its write asks the forge.
    let (gone, _) = waiting.clone().unblocked();
    let (gone, _) = crate::progress::settle(db, &id, &waiting, gone)?;
    crate::progress::rows::write(db, &id, &gone, now)?;
    assert!(removals::queued(db)?.is_empty());
    // Someone added it meanwhile, so the forge had it already.
    let outcomes = HashMap::from([(pair(42, 12), Ok(Recorded::Existing))]);
    forge::record_written(db, &id, &outcomes, now)?;
    assert!(removals::queued(db)?.is_empty());
    assert!(writes::orphans(db)?.is_empty());
    Ok(())
}

#[test]
fn a_pair_ties_one_dependency_however_its_issue_is_linked() {
    let linked = |url: &str| url.parse::<ItemRef>().unwrap();
    let blocker = "https://github.com/team/app/issues/12";
    let lower = named(&linked("https://github.com/team/app/issues/42"), blocker);
    let upper = named(&linked("https://GitHub.com/Team/App/issues/42"), blocker);
    assert_eq!(lower, upper);
    assert_eq!(lower.claim_subject(), upper.claim_subject());
}

#[test]
fn a_gitlab_issue_and_merge_request_of_one_number_are_different_blockers() {
    let issue: ItemRef = "https://gitlab.com/team/app/-/issues/42".parse().unwrap();
    assert_ne!(
        named(&issue, "https://gitlab.com/team/app/-/issues/12"),
        named(&issue, "https://gitlab.com/team/app/-/merge_requests/12"),
    );
}

/// What this machine, `laptop`, sees of the hub: the spaces of `desktop`
/// and of itself that work the issues `works` lists.
fn hub_view(works: &[(&str, &str)]) -> shoal_protocol::hub::directory::HubView {
    let spaces: Vec<_> = (works.iter())
        .map(|(machine, issue)| {
            serde_json::json!({
                "machine": machine, "reported_at": 0, "id": format!("{machine}-space"),
                "number": 9, "name": "work", "kind": "chat", "status": "working",
                "issues": [issue],
            })
        })
        .collect();
    serde_json::from_value(
        serde_json::json!({"machine": "laptop", "machines": [], "spaces": spaces}),
    )
    .unwrap()
}

#[test]
fn a_dependency_whose_issue_another_machine_works_stays_on_the_forge() {
    let issue = assigned(42);
    let elsewhere = hub_view(&[("desktop", "https://FORGE.example/team/app/issues/42")]);
    assert!(forge::works_elsewhere(&elsewhere, &issue));
    let here = hub_view(&[
        ("laptop", issue.url()),
        ("desktop", "https://forge.example/team/app/issues/43"),
    ]);
    assert!(!forge::works_elsewhere(&here, &issue));
}
