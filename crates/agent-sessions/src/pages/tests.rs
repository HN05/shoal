use super::{PAGE, Page, PageRecords};

/// A file of lines of `length` bytes each, newline included, `count` of
/// them.
fn lines(length: usize, count: usize) -> Vec<u8> {
    let line = format!("{}\n", "x".repeat(length - 1));
    line.repeat(count).into_bytes()
}

fn records(at: u64, bytes: &[u8]) -> Option<(u64, u64)> {
    let records = Page(1).records(at, bytes, false)?;
    Some((records.at, records.at + records.bytes.len() as u64))
}

#[test]
fn a_page_holds_the_records_that_start_in_its_span() {
    // Lines of 1,000 bytes: the first starting in page 1 starts at 263,000,
    // and the last at 524,000, ending at 525,000.
    let file = lines(1000, 600);
    let at = Page(1).read_from();

    let read = records(at, &file[at as usize..]);

    assert_eq!(read, Some((263_000, 525_000)));
}

#[test]
fn a_record_that_starts_at_a_page_s_start_is_the_page_s() {
    let file = lines(1024, 600);
    let at = Page(1).read_from();

    let read = records(at, &file[at as usize..]);

    assert_eq!(read, Some((PAGE, 2 * PAGE)));
}

#[test]
fn a_page_waits_for_the_end_of_its_last_record() {
    let file = lines(1000, 600);
    let at = Page(1).read_from();

    let short = &file[at as usize..524_500];

    assert_eq!(records(at, short), None);
    let to_end = Page(1).records(at, short, true).map(|read| read.at);
    assert_eq!(
        to_end,
        Some(263_000),
        "at the file's end its whole lines are the page's"
    );
}

#[test]
fn a_record_spanning_a_whole_page_leaves_it_empty() {
    let mut file = b"{}\n".to_vec();
    file.extend(lines(3 * PAGE as usize, 1));
    file.extend(b"{}\n");

    let read = records(0, &file);

    let after = 3 + 3 * PAGE;
    assert_eq!(read, Some((after, after)));
}

#[test]
fn page_0_starts_at_the_file_s_start() {
    let file = lines(1000, 300);

    let read = Page(0).records(0, &file, false);

    assert_eq!(
        read,
        Some(PageRecords {
            at: 0,
            bytes: &file[..263_000],
        })
    );
    assert_eq!(Page::of(PAGE - 1), Page(0));
    assert_eq!(Page::of(PAGE), Page(1));
}
