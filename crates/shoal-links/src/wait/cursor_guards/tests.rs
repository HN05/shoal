use super::*;

const ISSUE: &str = "https://forge.example/o/r/issues/1";

/// Guards of a daemon that started at `now`, and the time `seconds` after.
fn guards() -> (CursorGuards, impl Fn(i64) -> UnixTime) {
    let now = UnixTime::now();
    let guards = CursorGuards::new(Arc::default(), Arc::default());
    (guards, move |seconds| {
        UnixTime::from_seconds(now.seconds() + seconds)
    })
}

fn poll(at: UnixTime, read: u64) -> PollStart {
    PollStart { at, read }
}

/// Whether `guards` keep an observation of the issue for the space, from a
/// poll that began at `start`, taken from a read that began at `taken`.
fn kept(guards: &CursorGuards, start: PollStart, taken: Option<UnixTime>) -> bool {
    let id = SpaceId::from("space");
    let taken: HashMap<_, _> = taken
        .map(|began| (ISSUE.to_owned(), began))
        .into_iter()
        .collect();
    let observations = vec![(ISSUE.to_owned(), ())];
    !guards.fresh(&id, observations, start, &taken).is_empty()
}

fn took(guards: &CursorGuards, read: CursorRead, recorded_at: UnixTime) {
    let id = SpaceId::from("space");
    guards.took(&id, &[(ISSUE.to_owned(), read)], recorded_at);
}

#[test]
fn a_poll_that_began_before_a_read_the_cursor_took_is_left_out() {
    let (guards, at) = guards();
    let (earlier, later) = (poll(at(10), 1), poll(at(10), 2));
    assert!(kept(&guards, earlier, None));
    took(&guards, CursorRead::Own(later), at(11));
    assert!(!kept(&guards, earlier, None));
    assert!(kept(&guards, poll(at(12), 3), None));
}

#[test]
fn a_taken_read_that_began_before_the_cursor_recorded_a_read_is_left_out() {
    let (guards, at) = guards();
    took(&guards, CursorRead::Taken(at(10)), at(11));
    assert!(!kept(&guards, poll(at(20), 5), Some(at(9))));
    assert!(!kept(&guards, poll(at(20), 5), Some(at(11))));
    assert!(kept(&guards, poll(at(20), 5), Some(at(12))));
}
