use shoal_ids::member_ids::MemberId;
use shoal_protocol::{hub::pool::BidOutcome, placement::snapshot::Capacity};
use shoal_schedule::placement::pool::Bid;

use super::Window;

fn bid(machine: &str) -> Bid {
    Bid {
        machine: machine.to_owned().into(),
        capacity: Capacity::default(),
        displaces: false,
        seed_delay: None,
    }
}

fn member(id: &str) -> MemberId {
    id.to_owned().into()
}

fn bidders(window: &Window) -> Vec<MemberId> {
    window.bids().into_iter().map(|bid| bid.machine).collect()
}

#[test]
fn a_withdrawn_bid_leaves_the_window_and_its_waiting_call_loses() {
    let mut window = Window::opened_now();
    let mut outcome = window.join(bid("desk"), 0, Some(1));
    drop(window.join(bid("laptop"), 0, Some(1)));
    assert!(!window.withdraw(&member("desk")), "the laptop's bid stays");
    assert_eq!(bidders(&window), [member("laptop")]);
    assert!(matches!(outcome.try_recv(), Ok(BidOutcome::Lost)));
    assert!(window.withdraw(&member("laptop")), "no bid is left");
}

#[test]
fn an_ended_link_withdraws_only_the_bids_that_came_on_it() {
    let mut window = Window::opened_now();
    drop(window.join(bid("desk"), 0, Some(2)));
    drop(window.join(bid("laptop"), 0, Some(1)));
    assert!(
        !window.withdraw_link(&member("desk"), 1),
        "desk bid again on link 2"
    );
    assert_eq!(bidders(&window), [member("desk"), member("laptop")]);
    assert!(!window.withdraw_link(&member("laptop"), 1));
    assert_eq!(bidders(&window), [member("desk")]);
}

#[test]
fn a_bid_withdrawn_after_its_call_stopped_waiting_answers_nobody() {
    let mut window = Window::opened_now();
    let mut outcome = window.join(bid("desk"), 0, Some(1));
    window.unanswered(&member("desk"));
    assert!(window.withdraw_where(|bid, _| bid.machine == member("desk")));
    assert!(
        outcome.try_recv().is_err(),
        "the call answered pending already"
    );
}
