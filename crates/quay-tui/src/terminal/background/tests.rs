use super::{answered, parse};

#[test]
fn a_background_answer_gives_the_first_two_digits_of_each_part() {
    let answer = b"\x1b]11;rgb:1e1e/1e1e/2e2e\x1b\\\x1b[?62;22c";
    assert_eq!(parse(answer), Some((0x1e, 0x1e, 0x2e)));
    assert_eq!(parse(b"\x1b]11;rgb:ff/00/80\x07"), Some((0xff, 0x00, 0x80)));
}

#[test]
fn a_terminal_that_answers_only_its_attributes_tells_no_background() {
    assert_eq!(parse(b"\x1b[?62;22c"), None);
    assert_eq!(parse(b"\x1b]11;rgb:zz"), None);
}

#[test]
fn the_wait_ends_with_the_attributes_answer() {
    assert!(answered(b"\x1b]11;rgb:1e1e/1e1e/2e2e\x1b\\\x1b[?62;22c"));
    assert!(!answered(b"\x1b]11;rgb:1e1e/1e1e/2e2e\x1b\\"));
    assert!(!answered(b"\x1b[?62"));
}
