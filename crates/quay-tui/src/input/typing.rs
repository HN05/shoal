//! Typing into the field the main view shows: a thread's composer or
//! answer, or a field of a draft.
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use quay_core::{
    Msg,
    views::{
        Action, Main, Screen,
        thread::{DraftView, ThreadView},
    },
};
use shoal_protocol::item_numbers::ItemNumber;

use super::{
    Outcome,
    editing::{Edit, Field},
};
use crate::{
    draft,
    pane::BottomPane,
    shell::{DraftField, Mode, Shell, ThreadState},
};

/// Insert the pasted `text` into the field the main view shows, and go
/// on typing there.
pub fn paste(shell: &mut Shell, screen: &Screen, text: &str) -> Outcome {
    let writing = ThreadState {
        mode: Mode::Insert,
        composing: true,
        ..shell.thread.clone()
    };
    let Some(typed) = Typed::of(&writing, screen) else {
        return Outcome::none();
    };
    let field = Field::new(typed.text, writing.cursor).insert(&with_line_feeds(text));
    shell.thread = ThreadState {
        cursor: field.cursor,
        ..writing
    };
    Outcome::one(typed.edited(field.text))
}

/// The pasted `text` for a field of one line.
pub fn in_one_line(text: &str) -> String {
    with_line_feeds(text).replace('\n', " ")
}

/// The pasted `text` with each of its line ends, which a terminal may
/// send as a carriage return, as a line feed.
fn with_line_feeds(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// The field the keys edit.
pub struct Typed<'a> {
    text: &'a str,
    field: TypedField,
    /// What enter sends; none while the field has nothing to send.
    submit: Option<&'a Action>,
}

#[derive(Clone, Copy)]
enum TypedField {
    Composer,
    Branch,
    Answer(ItemNumber),
}

impl<'a> Typed<'a> {
    fn of(state: &ThreadState, screen: &'a Screen) -> Option<Self> {
        match &screen.main {
            Main::Thread(view) => Self::in_thread(state, view),
            Main::Draft(view) => Self::in_draft(state, view),
            Main::Empty | Main::Items(_) => None,
        }
    }

    pub fn in_thread(state: &ThreadState, view: &'a ThreadView) -> Option<Self> {
        match BottomPane::of(view, state) {
            BottomPane::Composer(composer) => Some(Self {
                text: &composer.text,
                field: TypedField::Composer,
                submit: composer.send.as_ref(),
            }),
            BottomPane::Question(card) => Some(Self {
                text: &card.answer,
                field: TypedField::Answer(card.thread),
                submit: card.submit.as_ref(),
            }),
            BottomPane::Approval(_) | BottomPane::Picks(_) | BottomPane::Quiet(_) => None,
        }
    }

    /// The field of the draft `view` the user types in, unless the keys go
    /// to one that chooses.
    pub fn in_draft(state: &ThreadState, view: &'a DraftView) -> Option<Self> {
        let (text, field) = match draft::shown(view, state.draft_field) {
            DraftField::Task => (&view.composer.text, TypedField::Composer),
            DraftField::Branch => (&view.branch, TypedField::Branch),
            DraftField::Item | DraftField::Mode | DraftField::Agent => return None,
        };
        Some(Self {
            text,
            field,
            submit: view.composer.send.as_ref(),
        })
    }

    /// The message that tells the core the field's text is now `text`.
    fn edited(&self, text: String) -> Msg {
        match self.field {
            TypedField::Composer => Msg::EditComposer(text),
            TypedField::Branch => Msg::EditBranch(text),
            TypedField::Answer(thread) => Msg::EditAnswer { thread, text },
        }
    }
}

/// What a key asks of the field the user types in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Asked {
    Edit(Edit),
    /// Send what the field holds.
    Submit,
    /// Clear the field, or quit when it is empty.
    Cancel,
    Nothing,
}

/// Edit the field `typed`, or send it.
pub fn key(shell: &mut Shell, typed: &Typed<'_>, key: KeyEvent, multiline: bool) -> Outcome {
    match asked(key, multiline) {
        Asked::Edit(edit) => edit_field(shell, typed, edit),
        Asked::Submit => Outcome::Send(
            typed
                .submit
                .map(|send| send.msg.clone())
                .into_iter()
                .collect(),
        ),
        Asked::Cancel if typed.text.is_empty() => Outcome::Quit,
        Asked::Cancel => {
            shell.thread.cursor = 0;
            Outcome::one(typed.edited(String::new()))
        }
        Asked::Nothing => Outcome::none(),
    }
}

/// What `key` asks of a field, which takes line breaks when `multiline`.
fn asked(key: KeyEvent, multiline: bool) -> Asked {
    let control = key.modifiers.contains(KeyModifiers::CONTROL);
    let alt = key.modifiers.contains(KeyModifiers::ALT);
    let newline = matches!(key.code, KeyCode::Char('j')) && control
        || key.code == KeyCode::Enter && (alt || key.modifiers.contains(KeyModifiers::SHIFT));
    let edit = match key.code {
        _ if newline && multiline => Edit::Insert('\n'),
        KeyCode::Enter => return Asked::Submit,
        KeyCode::Char('c') if control => return Asked::Cancel,
        KeyCode::Char('w') if control => Edit::DeleteWord,
        KeyCode::Char('u') if control => Edit::DeleteToStart,
        KeyCode::Char('k') if control => Edit::DeleteToEnd,
        KeyCode::Char('a') if control => Edit::Home,
        KeyCode::Char('e') if control => Edit::End,
        KeyCode::Char('b') if alt => Edit::WordLeft,
        KeyCode::Char('f') if alt => Edit::WordRight,
        KeyCode::Char(_) if control => return Asked::Nothing,
        KeyCode::Char(character) => Edit::Insert(character),
        KeyCode::Backspace if alt || control => Edit::DeleteWord,
        KeyCode::Backspace => Edit::Backspace,
        KeyCode::Delete => Edit::Delete,
        KeyCode::Left if alt || control => Edit::WordLeft,
        KeyCode::Right if alt || control => Edit::WordRight,
        KeyCode::Left => Edit::Left,
        KeyCode::Right => Edit::Right,
        KeyCode::Home => Edit::Home,
        KeyCode::End => Edit::End,
        KeyCode::Up => Edit::Up,
        KeyCode::Down => Edit::Down,
        _ => return Asked::Nothing,
    };
    Asked::Edit(edit)
}

/// Apply `edit` to the field `typed`, and tell the core when its text
/// changed.
fn edit_field(shell: &mut Shell, typed: &Typed<'_>, edit: Edit) -> Outcome {
    let before = Field::new(typed.text, shell.thread.cursor);
    let after = before.clone().apply(edit);
    shell.thread.cursor = after.cursor;
    match after.text == before.text {
        true => Outcome::none(),
        false => Outcome::one(typed.edited(after.text)),
    }
}

#[cfg(test)]
mod tests;
