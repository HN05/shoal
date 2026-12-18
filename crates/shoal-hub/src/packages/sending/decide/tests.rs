use super::*;

const NOW: UnixTime = UnixTime::from_seconds(1_700_000_000);

const UNLISTED: Conditions = Conditions {
    spaced: true,
    listed: false,
};

fn standing(state: SendState, sent: Option<&str>, tried: Option<UnixTime>) -> Standing {
    let unsent_since = (state != SendState::Current).then_some(NOW);
    Standing {
        state,
        sends: Sends {
            sent: sent.map(str::to_owned),
            tried_at: tried,
            unsent_since,
        },
        claimed: false,
    }
}

fn looked(before: &Standing, state: &str, spaced: bool) -> (Standing, Look) {
    let after = decide(before, Event::Looked { state, now: NOW });
    let look = look(
        &after,
        state.to_owned(),
        NOW,
        Conditions {
            spaced,
            listed: true,
        },
    );
    (after, look)
}

#[test]
fn a_space_needs_a_package_only_once_it_changed_and_the_last_try_is_old_enough() {
    let current = standing(SendState::Current, Some("b"), Some(NOW));
    assert_eq!(looked(&current, "b", true).1, Look::Current);
    assert_eq!(
        looked(&Standing::default(), "b", true).1,
        Look::Send("b".into())
    );
    let lately = standing(
        SendState::Current,
        Some("a"),
        Some(NOW - Duration::from_secs(60)),
    );
    let (after, look) = looked(&lately, "b", true);
    assert_eq!(look, Look::Wait(SEND_EVERY - Duration::from_secs(60)));
    assert_eq!(after.state, SendState::Changed);
    let long_ago = standing(SendState::Current, Some("a"), Some(NOW - SEND_EVERY));
    assert_eq!(looked(&long_ago, "b", true).1, Look::Send("b".into()));
}

#[test]
fn a_machine_at_risk_sends_a_changed_space_without_waiting() {
    let lately = standing(
        SendState::Changed,
        Some("a"),
        Some(NOW - Duration::from_secs(60)),
    );
    assert_eq!(looked(&lately, "b", false).1, Look::Send("b".into()));
    assert_eq!(looked(&lately, "a", false).1, Look::Current);
}

#[test]
fn a_failed_send_waits_before_its_retry_even_at_risk() {
    let sending = standing(
        SendState::Sending,
        Some("a"),
        Some(NOW - Duration::from_secs(60)),
    );
    let failed = decide(&sending, Event::Failed);
    assert_eq!(failed.state, SendState::Retrying);
    let (_, look) = looked(&failed, "b", false);
    assert_eq!(look, Look::Wait(SEND_EVERY - Duration::from_secs(60)));
}

#[test]
fn a_look_leaves_a_send_under_way_alone_and_resends_one_a_restart_cut_off() {
    let mut sending = standing(SendState::Sending, Some("a"), Some(NOW - SEND_EVERY));
    sending.claimed = true;
    assert_eq!(
        looked(&sending, "b", false),
        (sending.clone(), Look::Sending)
    );
    sending.claimed = false;
    let (after, look) = looked(&sending, "b", false);
    assert_eq!(
        (after.state, look),
        (SendState::Changed, Look::Send("b".into()))
    );
}

#[test]
fn a_changed_space_the_hub_does_not_list_yet_waits_for_its_listing_rather_than_the_spacing() {
    let refused = standing(
        SendState::Retrying,
        None,
        Some(NOW - Duration::from_secs(1)),
    );
    for before in [Standing::default(), refused] {
        let after = decide(
            &before,
            Event::Looked {
                state: "b",
                now: NOW,
            },
        );
        assert_eq!(look(&after, "b".into(), NOW, UNLISTED), Look::Unlisted);
    }
    let current = standing(SendState::Current, Some("b"), Some(NOW));
    let after = decide(
        &current,
        Event::Looked {
            state: "b",
            now: NOW,
        },
    );
    assert_eq!(look(&after, "b".into(), NOW, UNLISTED), Look::Current);
}

#[test]
fn a_kept_package_makes_the_space_current_with_what_it_holds() {
    let sending = standing(SendState::Sending, None, Some(NOW));
    let kept = decide(&sending, Event::Kept { state: "b" });
    assert_eq!(kept.state, SendState::Current);
    assert_eq!(kept.sends.sent.as_deref(), Some("b"));
    assert_eq!(kept.sends.unsent_since, None);
}

#[test]
fn a_package_the_hub_lacks_is_sent_again_from_then() {
    let current = standing(SendState::Current, Some("a"), Some(NOW - SEND_EVERY));
    let lacking = decide(&current, Event::Lacking { now: NOW });
    assert_eq!(lacking.state, SendState::Changed);
    assert_eq!(lacking.sends.unsent_since, Some(NOW));
    assert_eq!(looked(&lacking, "a", true).1, Look::Send("a".into()));
}

#[test]
fn a_failed_send_wakes_the_next_look_by_its_retry() {
    let soon = Duration::from_secs(60);
    assert_eq!(retry_due(None, false), None);
    assert_eq!(retry_due(None, true), Some(SEND_EVERY));
    assert_eq!(retry_due(Some(soon), true), Some(soon));
    assert_eq!(retry_due(Some(SEND_EVERY * 2), true), Some(SEND_EVERY));
}

mod properties;
