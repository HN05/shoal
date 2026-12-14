use super::*;
use shoal_protocol::state::BlockerKind;

#[test]
fn every_assignment_needs_an_open_blocker_to_hold_the_agent() {
    let issue = (BlockerKind::Issue, "i1".into());
    let pr = (BlockerKind::Pr, "pr2".into());
    let both = Waits::from([
        ("i3".into(), vec![issue.clone()]),
        ("i4".into(), vec![pr.clone()]),
    ]);
    let mut found = Lookups::from([(issue.clone(), Lookup::Open), (pr.clone(), Lookup::Open)]);
    assert_eq!(still_waiting(both.clone(), &found, &Waits::new()), both);
    found.insert(pr.clone(), Lookup::Failed("offline".into()));
    assert_eq!(still_waiting(both.clone(), &found, &both), both);
    assert_eq!(
        still_waiting(both.clone(), &found, &Waits::new()),
        Waits::new()
    );
    found.insert(pr, Lookup::Cleared("merged".into()));
    assert_eq!(still_waiting(both.clone(), &found, &both), Waits::new());
    let unblocked = Waits::from([("i3".into(), vec![issue]), ("i4".into(), vec![])]);
    assert_eq!(still_waiting(unblocked, &found, &both), Waits::new());
    assert_eq!(still_waiting(Waits::new(), &found, &both), Waits::new());
}

#[test]
fn a_local_blocker_survives_the_same_issue_dependency_clearing() {
    let target = (BlockerKind::Issue, "i1".into());
    let waits = Waits::from([("i2".into(), vec![target])]);
    let mut local = blockers(&waits).next().unwrap();
    local.reason = "wait for merge".into();
    let (after, _) = Plan::default().with_blocker(local.clone(), None).unwrap();
    let before = Plan {
        issue_waits: waits,
        ..after.clone()
    };
    assert_eq!(before.space_blockers(), after.space_blockers());
    assert_eq!(after.space_blockers(), [local]);
    let text = change_message(&after, &before);
    assert!(text.contains("i1 blocks assigned issue i2"), "{text}");
    let text = change_message(&before, &after);
    assert!(text.contains("still has local blockers"), "{text}");
}

#[test]
fn ignoring_the_last_dependency_of_one_assignment_releases_the_group() {
    let ignored: crate::blockers::Target = (BlockerKind::Issue, "i1".into());
    let other = (BlockerKind::Pr, "pr2".into());
    let plan = Plan {
        ignored_dependencies: [ignored.1.clone()].into(),
        ..Plan::default()
    };
    let mut waits = Waits::from([("i3".into(), vec![ignored.clone(), other.clone()])]);
    assert_eq!(
        plan.effective_waits(waits.clone()),
        Waits::from([("i3".into(), vec![other])])
    );
    waits.insert("i4".into(), vec![ignored]);
    assert_eq!(plan.effective_waits(waits), Waits::new());
}
