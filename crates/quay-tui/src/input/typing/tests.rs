use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::{Asked, asked};
use crate::input::editing::Edit;

fn with(code: KeyCode, modifiers: KeyModifiers) -> KeyEvent {
    KeyEvent::new(code, modifiers)
}

#[test]
fn enter_sends_and_a_modified_enter_breaks_the_line_of_a_field_that_takes_lines() {
    let enter = |modifiers| with(KeyCode::Enter, modifiers);
    assert_eq!(asked(enter(KeyModifiers::NONE), true), Asked::Submit);
    for modifiers in [KeyModifiers::ALT, KeyModifiers::SHIFT] {
        assert_eq!(
            asked(enter(modifiers), true),
            Asked::Edit(Edit::Insert('\n'))
        );
        assert_eq!(asked(enter(modifiers), false), Asked::Submit);
    }
    let control_j = with(KeyCode::Char('j'), KeyModifiers::CONTROL);
    assert_eq!(asked(control_j, true), Asked::Edit(Edit::Insert('\n')));
    assert_eq!(asked(control_j, false), Asked::Nothing);
}

#[test]
fn a_control_key_edits_or_does_nothing_and_never_types_its_letter() {
    let control = |character| with(KeyCode::Char(character), KeyModifiers::CONTROL);
    assert_eq!(asked(control('w'), true), Asked::Edit(Edit::DeleteWord));
    assert_eq!(asked(control('c'), true), Asked::Cancel);
    assert_eq!(asked(control('z'), true), Asked::Nothing);
    let plain = with(KeyCode::Char('z'), KeyModifiers::NONE);
    assert_eq!(asked(plain, true), Asked::Edit(Edit::Insert('z')));
}
