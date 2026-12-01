use super::*;
use crate::forge::items::{item::ItemState, link::ItemKind};

fn issue(number: u64) -> Item {
    Item {
        kind: ItemKind::Issue,
        number,
        url: format!("https://github.com/team/repo/issues/{number}")
            .parse()
            .unwrap(),
        title: format!("Issue {number}"),
        state: ItemState::Open,
        labels: Vec::new(),
        assignees: Vec::new(),
        milestone: None,
        pr: None,
    }
}

#[test]
fn a_failed_read_keeps_the_items_and_when_they_were_read() {
    let read = OpenItems::read(vec![issue(1)], UnixTime::from_seconds(100));
    let failed = read.clone().failed("offline".into());
    assert_eq!(failed.items, read.items);
    assert_eq!(failed.read_at, Some(UnixTime::from_seconds(100)));
    assert_eq!(failed.error.as_deref(), Some("offline"));
}

#[test]
fn a_read_clears_the_error_of_the_one_before() {
    let failed = OpenItems::default().failed("offline".into());
    assert_eq!(failed.read_at, None);
    let read = OpenItems::read(vec![issue(2)], UnixTime::from_seconds(200));
    assert_eq!(read.error, None);
    assert_eq!(read.items, vec![issue(2)]);
}
