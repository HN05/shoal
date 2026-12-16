use super::*;

#[test]
fn task_lists_give_steps_and_refuse_other_lines() {
    let steps = task_list("- [x] Reproduce\n\n  * [ ] Fix the timeout  \n- [X] Test\n").unwrap();
    let parsed: Vec<_> = (steps.iter())
        .map(|step| (step.name.as_str(), step.state))
        .collect();
    assert_eq!(
        parsed,
        [
            ("Reproduce", StepState::Done),
            ("Fix the timeout", StepState::Pending),
            ("Test", StepState::Done),
        ]
    );
    assert!(task_list("").unwrap().is_empty());
    let refused = task_list("- [x] Reproduce\nFix it\n").unwrap_err();
    assert!(format!("{refused:#}").starts_with("line 2"));
    assert!(task_list("- [~] Maybe\n").is_err());
    assert!(task_list("- [ ]   \n").is_err());
}

#[test]
fn steps_number_from_one_and_mark_the_current_step() {
    let progress = Progress {
        status: None,
        steps: (1..=10)
            .map(|at| shoal_protocol::progress::Step {
                name: format!("Step {at}"),
                done: at < 3,
                blockers: Vec::new(),
            })
            .collect(),
        current: Some(shoal_protocol::test_support::step_number(3)),
        blockers: Vec::new(),
        updated_at: crate::time::UnixTime::EPOCH,
    };
    let lines = step_lines(&progress, Palette::stdout(true));
    assert_eq!(lines[0], " 1. [x] Step 1");
    assert_eq!(lines[2], " 3. [ ] Step 3  (current)");
    assert_eq!(lines[9], "10. [ ] Step 10");
    assert_eq!(summary(&progress), "2/10 steps");
}

#[test]
fn an_invalid_status_line_is_refused_before_anything_changes() {
    assert!(changes(Some("two\nlines".into()), false).is_err());
    let cleared = changes(Some(String::new()), false).unwrap();
    assert_eq!(cleared, [ProgressChange::Status(None)]);
}

#[test]
fn blocked_steps_list_their_blockers_below_them() {
    let blocker = shoal_protocol::progress::RecordedBlocker {
        kind: crate::state::BlockerKind::Pr,
        target: "https://forge.example/o/r/pulls/8".into(),
        name: "https://forge.example/o/r/pulls/8".into(),
        reason: "Needs the API fix".into(),
        lookup_failed: Some("forge unreachable".into()),
    };
    let progress = Progress {
        status: None,
        steps: vec![shoal_protocol::progress::Step {
            name: "Fix".into(),
            done: false,
            blockers: vec![blocker],
        }],
        current: None,
        blockers: Vec::new(),
        updated_at: crate::time::UnixTime::EPOCH,
    };
    assert_eq!(
        step_lines(&progress, Palette::stdout(true)),
        [
            "1. [ ] Fix",
            "   Blocked by PR https://forge.example/o/r/pulls/8: Needs the API fix (lookup failed: forge unreachable)"
        ]
    );
    assert_eq!(summary(&progress), "0/1 steps, blocked");
}

#[test]
fn a_named_blocker_shows_its_stable_removal_target() {
    let blocker = RecordedBlocker {
        kind: crate::state::BlockerKind::Space,
        target: "space-id".into(),
        name: "API".into(),
        reason: "Wait for tests".into(),
        lookup_failed: None,
    };
    assert_eq!(
        blocker_lines(&[blocker]),
        ["Blocked by space API (space-id): Wait for tests"]
    );
}

#[test]
fn a_removed_blocker_shows_the_command_without_repeating_the_id_after_it() {
    let blocker = RecordedBlocker {
        kind: crate::state::BlockerKind::Space,
        target: "space-id".into(),
        name: shoal_protocol::progress::removed_blocker(
            &shoal_protocol::space_names::SpaceSelector::parse("s2").unwrap(),
            "space-id",
        ),
        reason: "Wait for tests".into(),
        lookup_failed: None,
    };
    let lines = blocker_lines(&[blocker]);
    assert_eq!(lines[0].matches("space-id").count(), 1, "{lines:?}");
    assert!(
        lines[0].contains("shoal set s2 --remove-blocker space-id: Wait"),
        "{lines:?}"
    );
}

/// Removing a blocker alone may pick a space below the caller's own, which
/// a change to the caller's own progress may not.
#[test]
fn removing_a_blocker_alone_picks_for_the_removal() {
    use shoal_protocol::protocol::{AgentMethod, Operation};
    let change =
        |changes_own, removes_blocker| match reporting(changes_own, removes_blocker).operation() {
            Operation::Agent(AgentMethod::SetProgress { change, .. }) => Some(change),
            _ => None,
        };
    assert!(matches!(
        change(false, true),
        Some(ProgressChange::RemoveBlocker { .. })
    ));
    assert!(matches!(
        change(true, true),
        Some(ProgressChange::Status(None))
    ));
    assert!(change(false, false).is_none());
}
