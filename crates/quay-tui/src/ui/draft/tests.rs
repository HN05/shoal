use quay_core::{
    Msg,
    fixtures::{REPOSITORY, model_with, space, workspace},
    views::{Main, thread::DraftView},
};

use super::drafted;
use crate::shell::{DraftField, ThreadState};

/// The draft of a new thread whose task is `task`.
fn draft(task: &str) -> DraftView {
    let mut model = model_with(vec![space(workspace("w1", 1, "fix", 0))]);
    model.update(Msg::NewThread(REPOSITORY.into()));
    model.update(Msg::EditComposer(task.to_owned()));
    match model.screen().main {
        Main::Draft(view) => *view,
        main => panic!("expected a draft: {main:?}"),
    }
}

fn typing_into(draft_field: DraftField, cursor: usize) -> ThreadState {
    ThreadState {
        draft_field,
        cursor,
        ..ThreadState::default()
    }
}

#[test]
fn the_cursor_shows_in_the_field_the_user_types_into() {
    let view = draft("Fix it\nand test it");
    let label = "Task    ".len();
    let in_task = drafted(&view, &typing_into(DraftField::Task, usize::MAX), 60, 5);
    assert_eq!(in_task.cursor, Some((4, label + "and test it".len())));
    let in_branch = drafted(&view, &typing_into(DraftField::Branch, 0), 60, 5);
    assert_eq!(in_branch.cursor, Some((2, label)));
}

#[test]
fn a_draft_that_starts_shows_no_cursor() {
    let mut view = draft("Fix it");
    view.starting = true;
    let starting = drafted(&view, &typing_into(DraftField::Task, 0), 60, 5);
    assert_eq!(starting.cursor, None);
}

#[test]
fn a_task_without_room_keeps_the_row_the_user_types_on() {
    let view = draft("Fix it\nand test it");
    let short = drafted(&view, &typing_into(DraftField::Task, usize::MAX), 60, 0);
    let label = "Task    ".len();
    assert_eq!(short.cursor, Some((3, label + "and test it".len())));
    assert_eq!(short.lines[3].to_string().trim(), "and test it");
}
