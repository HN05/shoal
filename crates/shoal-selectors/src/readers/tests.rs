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
