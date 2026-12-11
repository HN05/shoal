use agent_sessions::PAGE;
use proptest::{collection::vec, prelude::*, sample::select};
use serde_json::{Value, json};
use shoal_core::test_support::properties::config;

use super::kinds;
use crate::{
    fixtures::{
        SESSION_FILE, answered, called, prompted, replied, session_events, session_events_from,
        session_page,
    },
    transcript::Transcript,
};

/// What a record of a session tells: a prompt, a reply, a call or a
/// result, of few enough calls that results meet theirs.
fn record() -> impl Strategy<Value = Value> {
    let id = || select(vec!["a", "b", "c"]);
    prop_oneof![
        "[a-z]{1,6}".prop_map(|text| prompted(&text)),
        "[a-z]{1,6}".prop_map(|text| replied(&text)),
        id().prop_map(|id| called(id, "Bash", json!({"command": "ls"}))),
        (id(), any::<bool>()).prop_map(|(id, failed)| answered(id, "out", failed)),
    ]
}

proptest! {
    #![proptest_config(config())]

    #[test]
    fn entries_do_not_depend_on_how_a_follow_splits_the_records(
        records in vec(record(), 0..12),
        split in any::<prop::sample::Index>(),
    ) {
        let split = split.index(records.len() + 1);
        let mut whole = Transcript::default();
        whole.apply(session_events(records.clone()));
        let mut parts = Transcript::default();
        parts.apply(session_events(records[..split].to_vec()));
        let rest = records[split..].to_vec();
        parts.apply(session_events_from(SESSION_FILE, split as u64 * 100, rest));
        prop_assert_eq!(kinds(&parts), kinds(&whole));
    }

    #[test]
    fn a_page_read_before_the_end_gives_the_entries_of_the_whole_file(
        earlier in vec(record(), 0..8),
        later in vec(record(), 1..8),
    ) {
        let mut whole = Transcript::default();
        whole.apply(session_events([earlier.clone(), later.clone()].concat()));
        let mut held = Transcript::default();
        held.apply(session_events_from(SESSION_FILE, PAGE, later));
        held.prepend(session_page(SESSION_FILE, 0, earlier));
        prop_assert_eq!(kinds(&held), kinds(&whole));
    }
}
