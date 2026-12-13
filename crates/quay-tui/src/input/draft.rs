use crossterm::event::{KeyCode, KeyEvent};
use quay_core::views::thread::{Chooser, DraftView};

use super::{
    Outcome,
    typing::{self, Typed},
};
use crate::{
    draft,
    shell::{DraftField, Shell},
};

/// What `key` does in the draft of a new thread.
pub fn key(shell: &mut Shell, view: &DraftView, key: KeyEvent) -> Outcome {
    if view.starting {
        if matches!(key.code, KeyCode::Esc | KeyCode::Tab) {
            shell.enter_sidebar();
        }
        return Outcome::none();
    }
    let field = draft::shown(view, shell.thread.draft_field);
    match key.code {
        KeyCode::Tab => {
            shell.thread.draft_field = draft::after(view, field);
            shell.thread.cursor = usize::MAX;
            Outcome::none()
        }
        KeyCode::Esc => {
            shell.enter_sidebar();
            Outcome::none()
        }
        code => match (
            draft::chooser(view, field),
            Typed::in_draft(&shell.thread, view),
        ) {
            (Some(chooser), _) => choose(view, chooser, code),
            (None, Some(typed)) => typing::key(shell, &typed, key, field == DraftField::Task),
            (None, None) => Outcome::none(),
        },
    }
}

/// Choose the option beside the chosen one, or start the thread.
fn choose(view: &DraftView, chooser: &Chooser, code: KeyCode) -> Outcome {
    let action = match code {
        KeyCode::Char('l' | 'j' | ' ') | KeyCode::Right | KeyCode::Down => chooser.next(),
        KeyCode::Char('h' | 'k') | KeyCode::Left | KeyCode::Up => chooser.previous(),
        KeyCode::Enter => view.composer.send.as_ref(),
        _ => None,
    };
    Outcome::Send(
        action
            .map(|action| action.msg.clone())
            .into_iter()
            .collect(),
    )
}
