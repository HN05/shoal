use super::*;

fn text(lines: &[Line]) -> Vec<String> {
    lines.iter().map(|line| line.to_string()).collect()
}

#[test]
fn wraps_words_and_breaks_long_ones() {
    let spans = [Span::raw("the quick brown fox jumps")];
    assert_eq!(
        text(&wrap(&spans, 10, &[Span::raw("> ")], &[Span::raw("  ")])),
        ["> the", "  quick", "  brown", "  fox", "  jumps"]
    );
    let spans = [Span::raw("abcdefghij kl\nmn")];
    assert_eq!(
        text(&wrap(&spans, 6, &[], &[])),
        ["abcdef", "ghij", "kl", "mn"]
    );
}

#[test]
fn truncates_with_an_ellipsis() {
    assert_eq!(truncate("abcdef", 4), "abc…");
    assert_eq!(truncate("abc\ndef", 4), "abc");
}

#[test]
fn spaces_start_and_end_no_line_and_stay_between_words() {
    let spans = [Span::raw("  lead and   gaps  ")];
    assert_eq!(text(&wrap(&spans, 8, &[], &[])), ["lead and", "gaps"]);
}

#[test]
fn spaces_after_a_full_line_do_not_widen_it_before_a_word_longer_than_a_line() {
    let spans = [Span::raw("abcdef   ghijklmnop")];
    assert_eq!(
        text(&wrap(&spans, 6, &[], &[])),
        ["abcdef", "ghijkl", "mnop"]
    );
}

#[test]
fn a_word_longer_than_a_line_breaks_where_the_line_ends() {
    let spans = [Span::raw("ab "), Span::raw("cdefghijklmnop q")];
    assert_eq!(
        text(&wrap(&spans, 6, &[Span::raw("> ")], &[Span::raw("  ")])),
        ["> ab c", "  defg", "  hijk", "  lmno", "  p q"]
    );
    let wide = [Span::raw("wide 日本語日本語 x")];
    assert_eq!(
        text(&wrap(&wide, 7, &[], &[])),
        ["wide 日", "本語日", "本語 x"]
    );
}

#[test]
fn a_line_break_ends_the_line_with_what_it_holds() {
    let spans = [Span::raw("one\n\ntwo  \nthree")];
    assert_eq!(
        text(&wrap(&spans, 20, &[Span::raw("- ")], &[Span::raw("  ")])),
        ["- one", "  ", "  two", "  three"]
    );
    assert_eq!(
        text(&wrap(&[Span::raw("")], 7, &[Span::raw("> ")], &[])),
        ["> "]
    );
}
