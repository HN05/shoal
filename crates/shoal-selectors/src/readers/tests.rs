use super::*;

fn reader() -> Reader {
    Reader {
        repository: Some(RepositoryNumber::new(12)),
        space: Some(SpaceNumber::new(3)),
    }
}

#[test]
fn an_owner_the_reader_works_in_is_left_out() {
    let read = |text: &str| reader().read(text.parse().unwrap()).to_string();
    assert_eq!(read("r12/pr42"), "pr42");
    assert_eq!(read("s3/t2"), "t2");
}

#[test]
fn another_owner_stays() {
    let read = |text: &str| reader().read(text.parse().unwrap()).to_string();
    assert_eq!(read("r13/pr42"), "r13/pr42");
    assert_eq!(read("s4/t2"), "s4/t2");
    assert_eq!(read("pr42"), "pr42");
}

#[test]
fn a_reader_without_context_reads_the_whole_selector() {
    let selector: Selector = "r12/pr42".parse().unwrap();
    assert_eq!(Reader::default().read(selector), selector);
}

#[test]
fn a_whole_selector_takes_the_owner_the_context_gives() {
    let whole = |text: &str| reader().whole(text.parse().unwrap()).to_string();
    assert_eq!(whole("pr42"), "r12/pr42");
    assert_eq!(whole("t2"), "s3/t2");
    assert_eq!(whole("r13/pr42"), "r13/pr42");
    assert_eq!(whole("s7"), "s7");
}

#[test]
fn a_post_or_review_reads_the_entity_it_follows() {
    let read = |text: &str| reader().read(text.parse().unwrap()).to_string();
    assert_eq!(read("s3/t5/post2"), "t5/post2");
    assert_eq!(read("r12/i42/post1"), "i42/post1");
    assert_eq!(read("s3/review2"), "review2");
    assert_eq!(read("s4/review2"), "s4/review2");
    let whole = |text: &str| reader().whole(text.parse().unwrap()).to_string();
    assert_eq!(whole("t5/post2"), "s3/t5/post2");
    assert_eq!(whole("pr42/review1"), "r12/pr42/review1");
    assert_eq!(whole("review2"), "s3/review2");
}
