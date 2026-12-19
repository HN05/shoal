use super::*;
use shoal_protocol::launches::SpaceChoice;

/// A start in the review mode with every control a caller gives its agent.
fn controlled() -> Launch {
    serde_json::from_value(serde_json::json!({
        "mode": "review",
        "pr": {"named": "12"},
        "permissions": {"admin": "deny"},
        "blockers": ["1468"],
        "priority": 80,
        "now": true,
        "here": true,
        "task": ["Check the cancel paths"],
    }))
    .unwrap()
}

fn reviewer() -> ReviewerToStart {
    ReviewerToStart {
        space: "reviewer".into(),
        agent: "claude".into(),
        model: Default::default(),
        task: "Review 3".into(),
    }
}

#[test]
fn a_review_brief_precedes_the_prompt_and_leaves_agent_options_alone() {
    let given = Launch {
        prompt: Some("Check the cancel paths".into()),
        task: vec!["--fast".into()],
        ..controlled()
    };
    let launch = reviewer_start(given, reviewer());
    assert_eq!(
        launch.prompt.as_deref(),
        Some("Review 3\n\nCheck the cancel paths")
    );
    assert_eq!(launch.task, ["--fast"]);
}

#[test]
fn a_reviewer_start_keeps_what_its_caller_gives_the_agent() {
    let given = controlled();
    let launch = reviewer_start(given.clone(), reviewer());
    let expected = (
        given.permissions,
        given.blockers,
        given.priority,
        given.now,
        given.here,
    );
    let kept = (
        launch.permissions,
        launch.blockers,
        launch.priority,
        launch.now,
        launch.here,
    );
    assert_eq!(kept, expected);
    // It starts in the reviewer's workspace, not a new space the start
    // names.
    assert_eq!(
        launch.in_workspace,
        Some(SpaceChoice::Space(SpaceSelector::id(&"reviewer".into())))
    );
    assert_eq!(launch.pr, None);
    assert_eq!(launch.task, ["Review 3", "Check the cancel paths"]);
}

#[test]
fn a_continued_reviewer_s_start_keeps_its_controls_but_not_its_task() {
    let given = controlled();
    let launch = continued_reviewer_start(given.clone(), reviewer());
    assert_eq!(
        (launch.permissions, launch.priority),
        (given.permissions, given.priority)
    );
    assert_eq!(launch.task, ["Review 3"]);
}
