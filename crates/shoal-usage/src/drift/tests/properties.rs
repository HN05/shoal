use std::path::Path;

use proptest::{collection::vec, prelude::*};
use shoal_core::test_support::properties::config;

use super::*;

/// An event of the main agent's file, or of a subagent's, at a second.
fn events() -> impl Strategy<Value = Vec<Event>> {
    let event = (0u8..4, 0i64..40, any::<bool>()).prop_map(|(kind, second, main)| {
        let kind = match kind {
            0 => prompt(),
            1 => text(),
            2 => usage(),
            _ => event(EventKind::Error {
                message: "failed".to_owned(),
            }),
        };
        let event = at(second, kind);
        match main {
            true => event,
            false => Event {
                file: "subagents/agent-a1.jsonl".into(),
                ..event
            },
        }
    });
    vec(event, 0..30)
}

fn read(events: &[Event]) -> Pending {
    let mut pending = pending();
    pending.read(events);
    pending
}

proptest! {
    #![proptest_config(config())]

    #[test]
    fn the_judgement_does_not_depend_on_how_the_events_are_split_into_reads(
        events in events(),
        cuts in vec(any::<prop::sample::Index>(), 0..5),
        ended in 0i64..40,
    ) {
        let ended = UnixTime::from_seconds(ended);
        let mut whole = read(&events);
        let mut cuts: Vec<usize> = cuts.iter().map(|cut| cut.index(events.len() + 1)).collect();
        cuts.sort();
        let mut split = pending();
        let mut from = 0;
        for cut in cuts.into_iter().chain([events.len()]) {
            split.read(&events[from..cut]);
            from = cut;
        }
        prop_assert_eq!(split.take_until(ended), whole.take_until(ended));
        prop_assert_eq!(split.take_all(), whole.take_all());
    }

    #[test]
    fn a_repeated_end_judges_nothing_more(events in events(), ended in 0i64..40) {
        let ended = UnixTime::from_seconds(ended);
        let mut pending = read(&events);
        let _first = pending.take_until(ended);
        prop_assert_eq!(pending.take_until(ended), Gained::default());
    }

    #[test]
    fn an_end_leaves_the_turns_that_began_at_or_after_it_whole(
        events in events(),
        ended in 0i64..40,
    ) {
        let ended = UnixTime::from_seconds(ended);
        let mut pending = read(&events);
        let _taken = pending.take_until(ended);
        let at = |event: &Event| event.timestamp.as_deref().and_then(UnixTime::from_rfc3339);
        let later = events.iter().position(|event| {
            event.file == pending.main
                && matches!(event.kind, EventKind::UserMessage { .. })
                && at(event).is_some_and(|at| at >= ended)
        });
        let waiting = later.map_or(&events[..0], |later| &events[later..]);
        prop_assert_eq!(pending.take_all(), read(waiting).take_all());
    }

    #[test]
    fn a_subagents_events_change_no_judgement(events in events(), ended in 0i64..40) {
        let ended = UnixTime::from_seconds(ended);
        let main: Vec<Event> = (events.iter())
            .filter(|event| event.file.as_path() == Path::new("session.jsonl"))
            .cloned()
            .collect();
        let (mut all, mut alone) = (read(&events), read(&main));
        prop_assert_eq!(all.take_until(ended), alone.take_until(ended));
        prop_assert_eq!(all.take_all(), alone.take_all());
    }
}
