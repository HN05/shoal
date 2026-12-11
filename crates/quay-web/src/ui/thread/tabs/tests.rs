use quay_core::views::thread::{Author, Content, Said, ThreadTab, TimelineItem};
use shoal_protocol::item_numbers::ItemNumber;

use super::{Tab, shown};

fn thread(item: u32) -> ItemNumber {
    ItemNumber {
        item,
        ..ItemNumber::default()
    }
}

fn said_in(thread: Option<ItemNumber>) -> TimelineItem {
    TimelineItem {
        key: String::new(),
        time: String::new(),
        content: Content::Said(Said {
            author: Author::User,
            text: "Retry it".to_owned(),
            context: None,
            thread,
            pending: false,
        }),
    }
}

fn listed(item: u32) -> ThreadTab {
    ThreadTab {
        thread: thread(item),
        number: format!("3.{item}"),
        title: "Retry the fetch".to_owned(),
        waits: false,
        resolved: false,
    }
}

#[test]
fn the_session_shows_what_no_thread_holds() {
    let reply = TimelineItem {
        content: Content::Reply("Done".to_owned()),
        ..said_in(None)
    };

    assert!(Tab::Session.shows(&reply));
    assert!(Tab::Session.shows(&said_in(None)));
    assert!(!Tab::Session.shows(&said_in(Some(thread(1)))));
}

#[test]
fn a_thread_shows_only_its_own_posts() {
    let tab = Tab::Thread(thread(1));

    assert!(tab.shows(&said_in(Some(thread(1)))));
    assert!(!tab.shows(&said_in(Some(thread(2)))));
    assert!(!tab.shows(&said_in(None)));
}

#[test]
fn a_picked_thread_shows_in_its_space_while_listed() {
    let picked = Some(("#3".to_owned(), Tab::Thread(thread(1))));

    assert_eq!(shown("#3", &[listed(1)], &picked), Tab::Thread(thread(1)));
    assert_eq!(shown("#4", &[listed(1)], &picked), Tab::Session);
    assert_eq!(shown("#3", &[listed(2)], &picked), Tab::Session);
    assert_eq!(shown("#3", &[listed(1)], &None), Tab::Session);
}
