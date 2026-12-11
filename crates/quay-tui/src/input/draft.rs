use crossterm::event::{KeyCode, KeyEvent};
use quay_core::views::thread::DraftView;

use super::{
    Outcome,
    typing::{self, Typed},
};
use crate::shell::{DraftField, Focus, Shell};

/// What `key` does in the draft of a new thread.
pub fn key(shell: &mut Shell, view: &DraftView, key: KeyEvent) -> Outcome {
    if view.starting {
        if matches!(key.code, KeyCode::Esc | KeyCode::Tab) {
            shell.focus = Focus::Sidebar;
        }
        return Outcome::none();
    }
    match key.code {
        KeyCode::Tab => {
            shell.thread.draft_field = match shell.thread.draft_field {
                DraftField::Task => DraftField::Branch,
                DraftField::Branch => DraftField::Task,
            };
            shell.thread.cursor = usize::MAX;
            Outcome::none()
        }
        KeyCode::Esc => {
            shell.focus = Focus::Sidebar;
            Outcome::none()
        }
        _ => {
            let multiline = shell.thread.draft_field == DraftField::Task;
            typing::key(shell, &Typed::in_draft(&shell.thread, view), key, multiline)
        }
    }
}
