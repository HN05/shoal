use super::*;

const ISSUE: &str = "https://forge.example/o/r/issues/1";

fn at(seconds: i64) -> UnixTime {
    UnixTime::from_seconds(1_800_000_000 + seconds)
}

fn took(starts: &WatchStarts, id: &SpaceId, read: CursorRead) {
    starts.took(id, [(&ISSUE.to_owned(), read)].into_iter());
}

/// Watch starts where the space's watch of the issue started from a read
/// that began at 10 seconds, and the start of a poll that began before it.
fn started() -> (WatchStarts, SpaceId, PollStart) {
    let starts = WatchStarts::default();
    let id = SpaceId::from("space");
    let earlier = PollStart {
        at: at(10),
        read: starts.begin(),
    };
    let watch = PollStart {
        at: at(10),
        read: starts.begin(),
    };
    took(&starts, &id, CursorRead::Own(watch));
    (starts, id, earlier)
}

fn stale(starts: &WatchStarts, id: &SpaceId, poll: PollStart, taken: &[(&str, UnixTime)]) -> bool {
    let taken = (taken.iter())
        .map(|(url, began)| ((*url).to_owned(), *began))
        .collect();
    let urls = [ISSUE.to_owned()];
    !starts.stale(id, urls.iter(), poll, &taken).is_empty()
}

#[test]
fn a_poll_that_began_before_a_watch_started_is_stale_for_it() {
    let (starts, id, earlier) = started();
    assert!(stale(&starts, &id, earlier, &[]));
    let later = PollStart {
        at: at(10),
        read: starts.begin(),
    };
    assert!(!stale(&starts, &id, later, &[]));
}

#[test]
fn a_taken_read_is_stale_unless_it_began_in_a_later_second_than_the_watch() {
    let (starts, id, _) = started();
    let poll = PollStart {
        at: at(20),
        read: starts.begin(),
    };
    assert!(stale(&starts, &id, poll, &[(ISSUE, at(9))]));
    assert!(stale(&starts, &id, poll, &[(ISSUE, at(10))]));
    assert!(!stale(&starts, &id, poll, &[(ISSUE, at(11))]));
}

#[test]
fn a_poll_that_began_before_a_read_another_poll_recorded_is_stale_for_it() {
    let starts = WatchStarts::default();
    let id = SpaceId::from("space");
    let earlier = PollStart {
        at: at(10),
        read: starts.begin(),
    };
    let later = PollStart {
        at: at(10),
        read: starts.begin(),
    };
    assert!(!stale(&starts, &id, earlier, &[]));
    took(&starts, &id, CursorRead::Own(later));
    assert!(stale(&starts, &id, earlier, &[]));
}

#[test]
fn a_cursor_keeps_its_latest_read_when_an_earlier_one_is_noted_after_it() {
    let (starts, id, earlier) = started();
    took(&starts, &id, CursorRead::Own(earlier));
    assert!(stale(&starts, &id, earlier, &[]));
}

#[test]
fn a_poll_is_stale_for_a_taken_read_that_began_in_its_second_or_later() {
    let starts = WatchStarts::default();
    let id = SpaceId::from("space");
    let poll = PollStart {
        at: at(10),
        read: starts.begin(),
    };
    took(&starts, &id, CursorRead::Taken(at(9)));
    assert!(!stale(&starts, &id, poll, &[]));
    took(&starts, &id, CursorRead::Taken(at(10)));
    assert!(stale(&starts, &id, poll, &[]));
}

#[test]
fn a_space_that_is_gone_forgets_its_reads() {
    let starts = WatchStarts::default();
    let workspace = shoal_protocol::test_support::workspace("busy", "repo", "fix", "/r".as_ref());
    let space = Space::from(workspace);
    let earlier = PollStart {
        at: at(10),
        read: starts.begin(),
    };
    let later = PollStart {
        at: at(10),
        read: starts.begin(),
    };
    took(&starts, &space.id, CursorRead::Own(later));
    let listed = starts.mark();
    starts.keep_spaces(std::slice::from_ref(&space), listed);
    assert!(stale(&starts, &space.id, earlier, &[]));
    starts.keep_spaces(&[], listed);
    assert!(!stale(&starts, &space.id, earlier, &[]));
}

#[test]
fn a_space_that_took_a_read_after_the_list_keeps_it() {
    let starts = WatchStarts::default();
    let id = SpaceId::from("new");
    let earlier = PollStart {
        at: at(10),
        read: starts.begin(),
    };
    let listed = starts.mark();
    let later = PollStart {
        at: at(10),
        read: starts.begin(),
    };
    took(&starts, &id, CursorRead::Own(later));
    starts.keep_spaces(&[], listed);
    assert!(stale(&starts, &id, earlier, &[]));
}

#[test]
fn a_taken_read_is_stale_for_a_taken_read_that_began_in_its_second_or_later() {
    let starts = WatchStarts::default();
    let id = SpaceId::from("space");
    let poll = PollStart {
        at: at(20),
        read: starts.begin(),
    };
    took(&starts, &id, CursorRead::Taken(at(10)));
    assert!(stale(&starts, &id, poll, &[(ISSUE, at(9))]));
    assert!(stale(&starts, &id, poll, &[(ISSUE, at(10))]));
    assert!(!stale(&starts, &id, poll, &[(ISSUE, at(11))]));
}
