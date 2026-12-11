mod properties;

use super::{Edit, Field};

fn edited(text: &str, cursor: usize, edits: &[Edit]) -> (String, usize) {
    let field = (edits.iter()).fold(Field::new(text, cursor), |field, edit| field.apply(*edit));
    (field.text, field.cursor)
}

#[test]
fn typing_and_deleting_act_at_the_cursor() {
    assert_eq!(edited("ac", 1, &[Edit::Insert('b')]), ("abc".to_owned(), 2));
    assert_eq!(edited("aøc", 3, &[Edit::Backspace]), ("ac".to_owned(), 1));
    assert_eq!(edited("aøc", 1, &[Edit::Delete]), ("ac".to_owned(), 1));
    assert_eq!(edited("abc", 0, &[Edit::Backspace]), ("abc".to_owned(), 0));
    assert_eq!(edited("abc", 3, &[Edit::Delete]), ("abc".to_owned(), 3));
}

#[test]
fn word_edits_stop_at_whitespace() {
    assert_eq!(edited("fix the  cache", 14, &[Edit::WordLeft]).1, 9);
    assert_eq!(edited("fix the  cache", 9, &[Edit::WordLeft]).1, 4);
    assert_eq!(edited("fix the  cache", 3, &[Edit::WordRight]).1, 7);
    assert_eq!(
        edited("fix the  cache", 9, &[Edit::DeleteWord]),
        ("fix cache".to_owned(), 4)
    );
}

#[test]
fn line_edits_stay_on_the_cursors_line() {
    let text = "first\nsecond line\nthird";
    assert_eq!(edited(text, 9, &[Edit::Home]).1, 6);
    assert_eq!(edited(text, 9, &[Edit::End]).1, 17);
    assert_eq!(
        edited(text, 9, &[Edit::DeleteToStart]),
        ("first\nond line\nthird".to_owned(), 6)
    );
    assert_eq!(
        edited(text, 9, &[Edit::DeleteToEnd]),
        ("first\nsec\nthird".to_owned(), 9)
    );
}

#[test]
fn moving_up_and_down_keeps_the_column_or_takes_the_lines_end() {
    let text = "first\nsecond line\nthird";
    assert_eq!(edited(text, 9, &[Edit::Up]).1, 3);
    assert_eq!(edited(text, 16, &[Edit::Up]).1, 5);
    assert_eq!(edited(text, 16, &[Edit::Down]).1, 23);
    assert_eq!(edited(text, 2, &[Edit::Up]).1, 0);
    assert_eq!(edited(text, 20, &[Edit::Down]).1, 23);
}

#[test]
fn a_cursor_past_the_text_or_inside_a_character_moves_back() {
    assert_eq!(Field::new("aø", 9).cursor, 3);
    assert_eq!(Field::new("aø", 2).cursor, 1);
}
