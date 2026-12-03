use super::*;

fn after(state: Option<HandingState>, event: Event) -> Option<HandingState> {
    match decide(state, event) {
        Step::Unchanged => state,
        Step::Record(state) => Some(state),
        Step::Finish => None,
    }
}

#[test]
fn a_release_is_recorded_unconfirmed_before_the_word_goes_and_released_once_the_hub_took_it() {
    use HandingState::{Packaging, Placing, Released, Unconfirmed};
    let begin = Event::Begin {
        at: UnixTime::from_seconds(1),
    };
    let steps = [
        (begin, Packaging),
        (Event::Delivered, Placing),
        (Event::Releasing, Unconfirmed),
        (Event::Confirmed, Released),
    ];
    let mut state = None;
    for (event, expected) in steps {
        state = after(state, event);
        assert_eq!(state, Some(expected), "{event:?}");
    }
}

#[test]
fn a_space_whose_release_did_not_go_stays_and_goes_again_with_the_next_hand_over() {
    use HandingState::{Packaging, Placing, Stayed};
    for before in [Packaging, Placing] {
        assert_eq!(after(Some(before), Event::Stays), Some(Stayed));
    }
    let begin = Event::Begin {
        at: UnixTime::from_seconds(2),
    };
    assert_eq!(after(Some(Stayed), begin), Some(Packaging));
    assert!(!went(Stayed) && !gone(Stayed));
}

#[test]
fn an_unconfirmed_release_waits_for_the_hub_s_answer_and_the_rest_end_once_the_machine_is_back() {
    use HandingState::{Packaging, Placing, Released, Stayed, Unconfirmed};
    for ended in [Packaging, Placing, Released, Stayed] {
        assert_eq!(after(Some(ended), Event::Back), None, "{ended:?}");
    }
    assert_eq!(after(Some(Unconfirmed), Event::Back), Some(Unconfirmed));
    for went in [true, false] {
        assert_eq!(after(Some(Unconfirmed), Event::Answered { went }), None);
    }
}

#[test]
fn a_later_hand_over_leaves_out_what_may_have_gone_and_a_shutdown_what_is_under_way_too() {
    use HandingState::{Packaging, Placing, Released, Unconfirmed};
    assert!(went(Released) && went(Unconfirmed));
    assert!(!went(Packaging) && !went(Placing));
    assert!(gone(Packaging) && gone(Placing) && gone(Released) && gone(Unconfirmed));
    // A released space goes through no later hand-over.
    let begin = Event::Begin {
        at: UnixTime::from_seconds(3),
    };
    assert_eq!(after(Some(Released), begin), Some(Released));
}
