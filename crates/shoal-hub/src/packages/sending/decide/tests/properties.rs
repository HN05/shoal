//! Rules the decisions over a space's package sends keep for every input.
use proptest::{option, prelude::*};
use shoal_core::test_support::properties::config;

use super::super::{Event, SendState, Sends, Standing, decide};
use crate::time::UnixTime;

fn time() -> impl Strategy<Value = UnixTime> {
    (0..1_000_i64).prop_map(UnixTime::from_seconds)
}

fn package_state() -> impl Strategy<Value = String> {
    prop_oneof![Just("a".to_owned()), Just("b".to_owned())]
}

fn send_state() -> impl Strategy<Value = SendState> {
    prop_oneof![
        Just(SendState::Current),
        Just(SendState::Changed),
        Just(SendState::Sending),
        Just(SendState::Retrying),
    ]
}

/// Where a space's sends may stand: nothing the hub lacks while current,
/// and changes since some time while changed.
fn standing() -> impl Strategy<Value = Standing> {
    let sends = (option::of(package_state()), option::of(time()), time());
    (send_state(), sends, any::<bool>()).prop_map(|(state, (sent, tried_at, since), claimed)| {
        let unsent_since = match state {
            SendState::Current => None,
            _ => Some(since),
        };
        Standing {
            state,
            sends: Sends {
                sent,
                tried_at,
                unsent_since,
            },
            claimed,
        }
    })
}

/// An event, with the package state it names.
#[derive(Debug, Clone)]
enum Happened {
    Looked(String, UnixTime),
    Began(UnixTime),
    Kept(String),
    Failed,
    Lacking(UnixTime),
}

impl Happened {
    fn event(&self) -> Event<'_> {
        match self {
            Self::Looked(state, now) => Event::Looked { state, now: *now },
            Self::Began(now) => Event::Began { now: *now },
            Self::Kept(state) => Event::Kept { state },
            Self::Failed => Event::Failed,
            Self::Lacking(now) => Event::Lacking { now: *now },
        }
    }
}

fn happened() -> impl Strategy<Value = Happened> {
    prop_oneof![
        (package_state(), time()).prop_map(|(state, now)| Happened::Looked(state, now)),
        time().prop_map(Happened::Began),
        package_state().prop_map(Happened::Kept),
        Just(Happened::Failed),
        time().prop_map(Happened::Lacking),
    ]
}

proptest! {
    #![proptest_config(config())]

    /// An event that arrives twice, as after a crash or a retry, changes
    /// nothing the first one did not.
    #[test]
    fn a_repeated_event_changes_nothing_more(before in standing(), happened in happened()) {
        let once = decide(&before, happened.event());
        prop_assert_eq!(decide(&once, happened.event()), once);
    }

    /// A space's sends are current exactly while nothing it has is missing
    /// from the hub's package, whatever moved them there.
    #[test]
    fn only_current_sends_lack_nothing(before in standing(), happened in happened()) {
        let after = decide(&before, happened.event());
        prop_assert_eq!(
            after.sends.unsent_since.is_none(),
            after.state == SendState::Current,
            "{:?}",
            after
        );
    }
}
