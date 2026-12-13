use quay_core::{
    Msg,
    fixtures::{REPOSITORY, model_with, space, workspace},
    views::{Main, thread::DraftView},
};

use super::pane;
use crate::{
    shell::{DraftField, ThreadState},
    ui::{Palette, theme},
};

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
