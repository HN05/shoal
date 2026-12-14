use super::*;
use shoal_protocol::progress::{PlanStep, StepState};
use shoal_protocol::test_support::step_number;

#[test]
fn replacing_a_shared_target_preserves_the_step_and_unrelated_launch_wait() {
    let issue = (BlockerKind::Issue, "i1".to_owned());
    let pr = (BlockerKind::Pr, "pr2".to_owned());
    let run = (BlockerKind::CiRun, "ci3".to_owned());
    let launch = LaunchWaits {
        targets: vec![issue.clone(), pr.clone(), run.clone()],
        assignments: vec![vec![issue.1.clone()], vec![pr.1.clone()]],
    };
    let plan = Plan {
        status: Some("Building".into()),
        steps: vec![PlanStep {
            name: "Build".into(),
            state: StepState::Active,
            key: None,
        }],
        issue_waits: [("i4".into(), vec![issue.clone()])].into(),
        ..Plan::default()
    };
    let blocker = plan.space_blockers().pop().unwrap();
    let (plan, _) = plan
        .with_blocker(blocker.clone(), Some(step_number(1)))
        .unwrap();
    let (plan, _) = plan.with_blocker(blocker.clone(), None).unwrap();
    let before = visible(&plan, &launch, UnixTime::EPOCH);
    assert_eq!(before.blockers.len(), 3);
    let named = || Named {
        kind: issue.0,
        names: vec![issue.1.clone()],
    };
    let replacement = RecordedBlocker {
        target: "i5".into(),
        name: "i5".into(),
        ..blocker
    };
    let edit = Edit {
        remove: vec![named(), named()],
        add: vec![replacement.clone()],
        external: true,
    };
    let edited = edit.decide(plan, &launch).unwrap();
    let after = visible(&edited.plan, &edited.launch, UnixTime::EPOCH);
    assert_eq!(after.status, before.status);
    assert_eq!(after.steps, before.steps);
    assert_eq!(edited.launch.targets, [run]);
    assert!(edited.launch.assignments.is_empty());
    assert_eq!(after.blockers.len(), 2);
    assert_eq!(after.blockers[0], replacement);
    assert_eq!(edited.events.len(), 2);
    assert_eq!(edited.events[0].0, EventKind::BlockerRemoved);
    assert_eq!(edited.events[1].0, EventKind::BlockerAdded);
}
