use quay_core::{
    Model, Msg,
    fixtures::{REPOSITORY, model_with, space, start_choices, workspace},
    views::{Main, thread::DraftView},
};

use super::pane;
use crate::{
    shell::{DraftField, ThreadState},
    ui::{Palette, theme},
};

/// The draft of a new thread whose task is `task`.
fn draft(task: &str) -> DraftView {
    shown(&drafting(task))
}

fn drafting(task: &str) -> Model {
    let mut model = model_with(vec![space(workspace("w1", 1, "fix", 0))]);
    model.update(Msg::NewThread(REPOSITORY.into()));
    model.update(Msg::EditComposer(task.to_owned()));
    model
}

fn shown(model: &Model) -> DraftView {
    match model.screen().main {
        Main::Draft(view) => *view,
        main => panic!("expected a draft: {main:?}"),
    }
}

/// What the block of `pane` holds between its edges, without its bar.
fn written(pane: &super::Pane) -> Vec<String> {
    let lines = &pane.lines[theme::BLOCK_EDGE..pane.lines.len() - 1 - theme::BLOCK_EDGE];
    (lines.iter())
        .map(|line| line.to_string().trim_start_matches('▌').trim().to_owned())
        .collect()
}

fn typing_into(draft_field: DraftField, cursor: usize) -> ThreadState {
    ThreadState {
        draft_field,
        cursor,
        ..ThreadState::default()
    }
}

/// The pane of `view` at 60 columns, its task in at most `task_rows`.
fn drafted(view: &DraftView, state: &ThreadState, task_rows: usize) -> super::Pane {
    pane(view, state, Palette::default(), 60, task_rows)
}

#[test]
fn the_cursor_shows_in_the_field_the_user_types_into() {
    let view = draft("Fix it\nand test it");
    let (edge, indent) = (theme::BLOCK_EDGE, theme::BLOCK_INDENT);
    let in_task = drafted(&view, &typing_into(DraftField::Task, usize::MAX), 5);
    assert_eq!(
        in_task.cursor,
        Some((edge + 1, indent + "and test it".len()))
    );
    let in_branch = drafted(&view, &typing_into(DraftField::Branch, 0), 5);
    assert_eq!(in_branch.cursor, Some((edge + 3, indent + "branch ".len())));
}

#[test]
fn a_draft_that_starts_shows_no_cursor_and_no_keys() {
    let mut view = draft("Fix it");
    view.starting = true;
    view.composer.hint = Some("Starting".to_owned());
    let starting = drafted(&view, &typing_into(DraftField::Task, 0), 5);
    assert_eq!(starting.cursor, None);
    let last = starting.lines.last().unwrap().to_string();
    assert_eq!(last.trim(), "Starting");
}

#[test]
fn a_task_without_room_keeps_the_row_the_user_types_on() {
    let view = draft("Fix it\nand test it");
    let short = drafted(&view, &typing_into(DraftField::Task, usize::MAX), 0);
    let (edge, indent) = (theme::BLOCK_EDGE, theme::BLOCK_INDENT);
    assert_eq!(short.cursor, Some((edge, indent + "and test it".len())));
    let typed_on = short.lines[edge].to_string();
    assert!(typed_on.contains("and test it"), "{typed_on}");
}

#[test]
fn the_mode_and_agent_show_under_the_branch_once_the_daemon_offers_them() {
    let mut model = drafting("Fix it");
    let unread = drafted(&shown(&model), &typing_into(DraftField::Task, 0), 5);
    assert_eq!(
        written(&unread),
        ["Fix it", "", "branch empty starts without a worktree"]
    );
    model.update(Msg::StartChoicesRead {
        of: quay_core::starts::StartOf::repository(REPOSITORY.into()),
        choices: start_choices(&["claude", "codex"], Some("codex")),
    });

    let offered = drafted(&shown(&model), &typing_into(DraftField::Agent, 0), 5);

    let starts_with = written(&offered).pop().unwrap();
    assert_eq!(starts_with, "mode worker   agent ‹ codex ›");
    assert_eq!(offered.cursor, None);
    let keys = offered.lines.last().unwrap().to_string();
    assert!(keys.contains("h l choose"), "{keys}");
}

#[test]
fn the_item_a_draft_starts_on_shows_in_its_branch_s_place_with_its_keys() {
    let mut model = drafting("");
    model.update(Msg::NewThreadOn {
        repository: REPOSITORY.into(),
        item: quay_core::starts::TitledItem {
            item: quay_core::starts::StartItem::Pr(9),
            title: "Fix the login".to_owned(),
        },
    });

    let on_item = drafted(&shown(&model), &typing_into(DraftField::Item, 0), 5);

    assert_eq!(
        written(&on_item),
        [
            "Anything to add to what it says? Optional.",
            "",
            "PR #9 Fix the login"
        ]
    );
    assert_eq!(on_item.cursor, None);
    let keys = on_item.lines.last().unwrap().to_string();
    assert!(keys.contains("x start without it"), "{keys}");
}

#[test]
fn a_mode_without_a_workspace_shows_no_branch() {
    let mut model = drafting("Plan it");
    model.update(Msg::StartChoicesRead {
        of: quay_core::starts::StartOf::repository(REPOSITORY.into()),
        choices: start_choices(&["claude"], None),
    });
    model.update(Msg::ChooseMode("plan".into()));
    let planned = drafted(&shown(&model), &typing_into(DraftField::Branch, 0), 5);
    assert_eq!(
        written(&planned),
        ["Plan it", "", "mode plan   agent claude"]
    );
    let (edge, indent) = (theme::BLOCK_EDGE, theme::BLOCK_INDENT);
    assert_eq!(
        planned.cursor,
        Some((edge, indent)),
        "the task takes the keys"
    );
}
