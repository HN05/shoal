use proptest::{collection::vec, prelude::*};
use shoal_core::test_support::properties::config;

use super::super::{Edit, Field};

fn text() -> impl Strategy<Value = String> {
    "[a-zé界 \n]{0,24}"
}

fn moves() -> impl Strategy<Value = Edit> {
    prop_oneof![
        Just(Edit::Left),
        Just(Edit::Right),
        Just(Edit::WordLeft),
        Just(Edit::WordRight),
        Just(Edit::Home),
        Just(Edit::End),
        Just(Edit::Up),
        Just(Edit::Down),
    ]
}

fn edits() -> impl Strategy<Value = Edit> {
    prop_oneof![
        moves(),
        any::<char>().prop_map(Edit::Insert),
        Just(Edit::Backspace),
        Just(Edit::Delete),
        Just(Edit::DeleteWord),
        Just(Edit::DeleteToStart),
        Just(Edit::DeleteToEnd),
    ]
}

fn edited(text: &str, cursor: usize, edits: &[Edit]) -> Field {
    (edits.iter()).fold(Field::new(text, cursor), |field, edit| field.apply(*edit))
}

proptest! {
    #![proptest_config(config())]

    #[test]
    fn the_cursor_stays_at_a_character_s_start_within_the_text(
        text in text(),
        cursor in 0usize..80,
        edits in vec(edits(), 0..16),
    ) {
        let field = edited(&text, cursor, &edits);
        prop_assert!(field.text.is_char_boundary(field.cursor), "{field:?}");
    }

    #[test]
    fn a_move_changes_no_text(
        text in text(),
        cursor in 0usize..80,
        moves in vec(moves(), 0..16),
    ) {
        prop_assert_eq!(edited(&text, cursor, &moves).text, text);
    }

    #[test]
    fn backspace_takes_back_what_was_typed(
        text in text(),
        cursor in 0usize..80,
        typed in any::<char>(),
    ) {
        let before = Field::new(&text, cursor);
        let after = before.clone().apply(Edit::Insert(typed)).apply(Edit::Backspace);
        prop_assert_eq!(after, before);
    }
}
