use super::*;

const ISSUE: &str = "https://forge.example/o/r/issues/1";

fn at(seconds: i64) -> UnixTime {
    UnixTime::from_seconds(1_800_000_000 + seconds)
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
    starts.took(&id, [ISSUE.to_owned()].iter(), watch);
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
    starts.took(&id, [ISSUE.to_owned()].iter(), later);
    assert!(stale(&starts, &id, earlier, &[]));
}

#[test]
fn a_cursor_keeps_its_latest_read_when_an_earlier_one_is_noted_after_it() {
    let (starts, id, earlier) = started();
    starts.took(&id, [ISSUE.to_owned()].iter(), earlier);
    assert!(stale(&starts, &id, earlier, &[]));
}
