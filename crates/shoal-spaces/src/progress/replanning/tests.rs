use crate::follow_ups::FollowUp;
use crate::progress::Plan;
use crate::progress::blockers::Stored;
use crate::progress::replanning::*;
use crate::state::BlockerKind;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::progress::{MAX_STEPS, PlanStep, ProgressChange, RecordedBlocker, StepState};
use shoal_protocol::test_support::step_number;

fn step(name: &str) -> PlanStep {
    PlanStep {
        name: name.to_owned(),
        state: StepState::Pending,
        key: None,
    }
}

fn steps(names: &[&str]) -> Vec<PlanStep> {
    names.iter().copied().map(step).collect()
}

fn issue(number: u64) -> RecordedBlocker {
    let url = format!("https://forge.example/team/app/issues/{number}");
    RecordedBlocker {
        kind: BlockerKind::Issue,
        target: url.clone(),
        name: url,
        reason: "Needs the fix".into(),
        lookup_failed: None,
    }
}

/// A plan of steps named `names`, with the blocker of issue 7 on step
/// `blocked`.
fn plan(names: &[&str], blocked: usize) -> Plan {
    let plan = Plan::default().changed(ProgressChange::Steps(steps(names)));
    let step = Some(step_number(blocked));
    plan.with_blocker(issue(7), step).unwrap().0
}

fn replanned(plan: Plan, names: &[&str]) -> (Plan, Followed) {
    plan.replanned(ProgressChange::Steps(steps(names)))
}

fn blocked_steps(plan: &Plan) -> Vec<String> {
    let progress = plan.progress(crate::time::UnixTime::EPOCH);
    (progress.steps.into_iter())
        .filter(|step| !step.blockers.is_empty())
        .map(|step| step.name)
        .collect()
}

fn told(followed: &Followed) -> Option<(&'static str, String)> {
    Some(match followed.told(&SpaceId::from("space"))? {
        FollowUp::TellAgent(_, _, text) => ("next turn", text),
        FollowUp::WakeAgent(_, _, text) => ("wake", text),
        other => panic!("unexpected follow-up {other:?}"),
    })
}

#[test]
fn a_renamed_step_keeps_its_blocker_and_the_agent_hears_where_it_went() {
    let before = plan(&["PR 1", "PR 2", "PR 3: re-key"], 3);
    let (after, followed) = replanned(before, &["PR 1", "PR 2", "PR 3: re-key by ID"]);
    assert_eq!(blocked_steps(&after), ["PR 3: re-key by ID"]);
    assert!(followed.dropped.is_empty());
    let (delivery, text) = told(&followed).unwrap();
    assert_eq!(delivery, "next turn");
    let removal = "--remove-blocker https://forge.example/team/app/issues/7 --step 3";
    assert!(text.contains(removal), "{text}");
}

#[test]
fn a_step_dropped_with_its_blocker_wakes_the_agent_with_the_blocker_to_add_again() {
    let before = plan(&["Build", "Ship"], 2);
    // Another step besides the new name: a rename cannot be told apart.
    let (after, followed) = replanned(before, &["Build", "Test", "Release"]);
    assert!(after.blockers.is_empty());
    let dropped: Vec<_> = (followed.dropped.iter())
        .map(|event| (event.step.as_deref(), event.blocker.target.as_str()))
        .collect();
    let target = "https://forge.example/team/app/issues/7";
    assert_eq!(dropped, [(Some("Ship"), target)]);
    let (delivery, text) = told(&followed).unwrap();
    assert_eq!(delivery, "wake");
    assert!(text.contains(&format!("--add-blocker {target}")), "{text}");
}

#[test]
fn a_change_that_keeps_every_blocked_step_tells_nothing() {
    let before = plan(&["Build", "Ship"], 2);
    let (after, followed) = replanned(before, &["Plan", "Build", "Ship"]);
    assert_eq!(blocked_steps(&after), ["Ship"]);
    assert!(followed.moved.is_empty() && followed.dropped.is_empty());
    assert_eq!(told(&followed), None);
}

#[test]
fn a_rename_in_a_plan_longer_than_shoal_keeps_compares_the_steps_it_keeps() {
    let names: Vec<String> = (1..=MAX_STEPS + 1).map(|n| format!("Step {n}")).collect();
    let mut renamed = names.clone();
    renamed[1] = "Step 2, reworded".into();
    let before = plan(&self::names(&names), 2);
    let (after, followed) = replanned(before, &self::names(&renamed));
    assert_eq!(blocked_steps(&after), ["Step 2, reworded"]);
    assert!(followed.dropped.is_empty());
}

#[test]
fn a_notice_of_many_dropped_blockers_lists_the_first_and_counts_the_rest() {
    let long = |n: usize| format!("{n:0>500}");
    let names: Vec<String> = (1..=MAX_STEPS).map(long).collect();
    let mut plan = Plan::default().changed(ProgressChange::Steps(steps(&self::names(&names))));
    for number in 1..=MAX_STEPS {
        let blocker = RecordedBlocker {
            reason: "r".repeat(500),
            ..issue(u64::try_from(number).unwrap())
        };
        plan = plan
            .with_blocker(blocker, Some(step_number(number)))
            .unwrap()
            .0;
    }
    let (_, followed) = replanned(plan, &[]);
    assert_eq!(followed.dropped.len(), MAX_STEPS);
    let (delivery, text) = told(&followed).unwrap();
    assert_eq!(delivery, "wake");
    let listed = text.matches("--add-blocker").count();
    assert_eq!(listed, MAX_LISTED, "{text}");
    let more = format!("{} more", MAX_STEPS - MAX_LISTED);
    assert!(text.contains(&more), "{text}");
}

#[test]
fn only_a_name_that_changed_in_place_reads_as_a_rename() {
    let renamed = |before: &[&str], after: &[&str]| renames(&steps(before), &steps(after));
    let pair = |from: &str, to: &str| (from.to_owned(), to.to_owned());
    assert_eq!(renamed(&["A", "B"], &["A", "C"]), [pair("B", "C")]);
    // Steps that swap places keep their names, and their blockers by them.
    assert_eq!(renamed(&["A", "B"], &["B", "A"]), []);
    // A step that took a name the plan had is that step moved.
    assert_eq!(renamed(&["A", "B", "C"], &["A", "C", "D"]), []);
    assert_eq!(renamed(&["A", "B"], &["A", "B", "C"]), []);
    let mut keyed = steps(&["A", "B"]);
    keyed[1].key = Some("2".into());
    assert_eq!(renames(&keyed, &steps(&["A", "C"])), []);
}

fn names(names: &[String]) -> Vec<&str> {
    names.iter().map(String::as_str).collect()
}

proptest::proptest! {
    #![proptest_config(shoal_core::test_support::properties::config())]

    /// A change of the steps keeps, moves or drops each step blocker,
    /// tells the agent of each it moved or dropped, and leaves none on a
    /// step the plan lacks.
    #[test]
    fn a_step_blocker_stays_moves_or_goes_and_the_agent_hears_of_each_change(
        before in proptest::collection::vec("[a-d]", 1..5),
        blocked in 1..5usize,
        after in proptest::collection::vec("[a-e]", 0..5),
    ) {
        let blocked = blocked.min(before.len());
        let start = plan(&names(&before), blocked);
        let (end, followed) = replanned(start, &names(&after));
        let kept = !end.blockers.is_empty();
        let changes = followed.moved.len() + followed.dropped.len();
        let old = &before[blocked - 1];
        let stayed = after.contains(old);
        proptest::prop_assert_eq!(kept, stayed || !followed.moved.is_empty());
        proptest::prop_assert_eq!(changes, usize::from(!stayed));
        proptest::prop_assert_eq!(told(&followed).is_some(), !stayed);
        let on_a_step = |stored: &Stored| {
            (stored.step.as_ref()).is_some_and(|it| end.steps.iter().any(|step| it.names(step)))
        };
        proptest::prop_assert!(end.blockers.iter().all(on_a_step));
    }
}
