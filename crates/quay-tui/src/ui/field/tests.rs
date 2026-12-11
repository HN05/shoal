use ratatui::text::Span;

use super::{field, rows};

fn shown(
    text: &str,
    cursor: usize,
    columns: usize,
    max_rows: usize,
) -> (Vec<String>, (usize, usize)) {
    let view = field(text, cursor, "Write", &Span::raw("> "), columns, max_rows);
    let lines = view.lines.iter().map(ToString::to_string).collect();
    (lines, view.cursor)
}

#[test]
fn rows_break_at_newlines_spaces_and_full_lines() {
    let text = "ab cd ef\nabcdefgh";
    let rows: Vec<_> = rows(text, 6).into_iter().map(|row| &text[row]).collect();
    assert_eq!(rows, ["ab cd ", "ef", "abcdef", "gh"]);
}

#[test]
fn an_empty_field_shows_its_placeholder_with_the_cursor_after_the_prompt() {
    assert_eq!(shown("", 0, 20, 4), (vec!["> Write".to_owned()], (0, 2)));
}

#[test]
fn the_cursor_sits_on_the_row_and_column_of_its_offset() {
    let (lines, cursor) = shown("ab cd ef", 7, 8, 4);
    assert_eq!(lines, ["> ab cd ", "  ef"]);
    assert_eq!(cursor, (1, 3));
}

#[test]
fn a_field_with_more_rows_than_fit_shows_those_that_end_at_the_cursor() {
    let (lines, cursor) = shown("one\ntwo\nthree\nfour", 13, 20, 2);
    assert_eq!(lines, ["  two", "  three"]);
    assert_eq!(cursor, (1, 7));
}

#[test]
fn a_field_without_room_still_shows_the_cursors_row() {
    let (lines, cursor) = shown("one\ntwo", 5, 20, 0);
    assert_eq!(lines, ["  two"]);
    assert_eq!(cursor, (0, 3));
}

#[test]
fn a_cursor_past_the_text_sits_at_its_end() {
    assert_eq!(shown("ab cd ef", usize::MAX, 8, 4).1, (1, 4));
}

#[test]
fn a_cursor_inside_a_character_sits_before_it() {
    assert_eq!(shown("aé", 2, 8, 4).1, (0, 3));
}
