use super::*;

#[test]
fn pages_short_by_the_code_comments_alone_read_on() {
    assert!(!past_end(0, 0));
    assert!(!past_end(47, 47));
    assert!(!past_end(47 + PAGE_SIZE - 1, 47));
}

#[test]
fn a_page_short_beyond_the_code_comments_passes_the_end() {
    assert!(past_end(PAGE_SIZE, 0));
    assert!(past_end(47 + PAGE_SIZE, 47));
}
