use shoal_protocol::launches::{
    ItemChoice, Launch,
    settling::{Answers, Dialogue, ModeOption, OpenChoice, Starts},
};
use shoal_protocol::placement::snapshot::{Mode, Weight};

use super::{open_among, picks_before_placement};
use shoal_core::launches::fit::ModeFit;

fn picking() -> Dialogue {
    Dialogue {
        answers: Answers::Picks,
        starts: Starts::Agent,
        ..Dialogue::default()
    }
}

#[test]
fn only_a_picking_caller_picks_a_mode_nothing_else_settles_before_placement() {
    let issue = Launch {
        repository: Some("app".into()),
        ..Launch::default()
    };
    assert!(picks_before_placement(&issue, &picking()));
    let unanswered = Dialogue {
        answers: Answers::Prompts,
        ..picking()
    };
    assert!(!picks_before_placement(&issue, &unanswered));
    let creation = Dialogue {
        starts: Starts::Workspace,
        ..picking()
    };
    assert!(!picks_before_placement(&issue, &creation));
    let named = Launch {
        mode: Some("plan".into()),
        ..issue.clone()
    };
    assert!(!picks_before_placement(&named, &picking()));
    // An item the caller picks later may carry the labels that settle it.
    let picked_item = Launch {
        issue: Some(ItemChoice::Pick),
        ..issue
    };
    assert!(!picks_before_placement(&picked_item, &picking()));
}

fn mode(name: &str, worktree: bool) -> Mode {
    Mode {
        name: name.into(),
        worktree,
        branch: true,
        repository: true,
        label: None,
        weight: Weight::Light,
    }
}

fn names(open: Option<OpenChoice>) -> Vec<String> {
    match open {
        Some(OpenChoice::Mode { options }) => (options.iter())
            .map(|option: &ModeOption| option.name.to_string())
            .collect(),
        other => panic!("expected a mode choice, got {other:?}"),
    }
}

#[test]
fn the_open_modes_put_the_usual_one_first_and_leave_a_lone_one_open() {
    let modes = vec![
        mode("plan", false),
        mode("chat", false),
        mode("worker", true),
    ];
    assert_eq!(
        names(open_among(modes.clone(), ModeFit::default())),
        ["worker", "plan", "chat"]
    );
    let chat = ModeFit {
        worktree: Some(false),
        ..ModeFit::default()
    };
    assert_eq!(names(open_among(modes, chat)), ["chat", "plan", "worker"]);
    assert_eq!(names(open_among(vec![mode("plan", false)], chat)), ["plan"]);
    assert!(open_among(Vec::new(), chat).is_none());
}
