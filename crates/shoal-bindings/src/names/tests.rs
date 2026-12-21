use super::*;

#[test]
fn names_split_into_words_at_case_changes_and_separators() {
    assert_eq!(snake("ThreadKind"), "thread_kind");
    assert_eq!(snake("false-positive"), "false_positive");
    assert_eq!(snake("Edit2"), "edit2");
    assert_eq!(upper_snake("log_entry"), "LOG_ENTRY");
    assert_eq!(pascal("open_items"), "OpenItems");
    assert_eq!(pascal("PRStatus"), "Prstatus");
}

#[test]
fn a_signed_value_names_its_sign() {
    assert_eq!(constant("+1"), "PLUS_1");
    assert_eq!(constant("-1"), "MINUS_1");
    assert_eq!(constant("false-positive"), "FALSE_POSITIVE");
}

#[test]
fn a_keyword_takes_a_trailing_underscore() {
    assert_eq!(identifier("from", &["from", "in"]), "from_");
    assert_eq!(identifier("space", &["from", "in"]), "space");
}
