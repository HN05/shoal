use shoal_ids::{bid_ids::BidId, member_ids::MemberId};
use shoal_protocol::{hub::pool::BidOutcome, placement::snapshot::Capacity};
use shoal_schedule::placement::pool::{Bid, WINDOW};

use super::{Joining, Window};

/// The bid `<machine>-<link>` of `machine`, which came on `link`.
fn joining(machine: &str, link: u64) -> Joining {
    Joining {
        id: id(&format!("{machine}-{link}")),
        bid: Bid {
            machine: member(machine),
            capacity: Capacity::default(),
            seed_delay: None,
        },
        revision: 0,
        link: Some(link),
    }
}

fn id(id: &str) -> BidId {
    id.to_owned().into()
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
    let mut outcome = window.join(joining("desk", 1));
    drop(window.join(joining("laptop", 1)));
    assert!(window.withdraw(&id("desk-1")));
    assert_eq!(bidders(&window), [member("laptop")]);
    assert!(matches!(outcome.try_recv(), Ok(BidOutcome::Lost)));
    assert!(!window.withdraw(&id("desk-1")), "it left already");
}

#[test]
fn a_late_withdrawal_leaves_the_machine_s_newer_bid() {
    let mut window = Window::opened_now();
    let mut earlier = window.join(joining("desk", 1));
    let mut newer = window.join(joining("desk", 2));
    assert!(earlier.try_recv().is_err(), "the newer bid took its place");
    assert!(!window.withdraw(&id("desk-1")));
    assert_eq!(window.id_of(&member("desk")), Some(id("desk-2")));
    assert!(newer.try_recv().is_err(), "it still waits for its outcome");
}

#[test]
fn an_ended_link_withdraws_only_the_bids_that_came_on_it() {
    let mut window = Window::opened_now();
    drop(window.join(joining("desk", 2)));
    drop(window.join(joining("laptop", 1)));
    window.withdraw_link(&member("desk"), 1);
    assert_eq!(bidders(&window), [member("desk"), member("laptop")]);
    window.withdraw_link(&member("laptop"), 1);
    assert_eq!(bidders(&window), [member("desk")]);
}

#[tokio::test(start_paused = true)]
async fn a_window_its_bids_left_stays_until_it_closes() {
    let mut window = Window::opened_now();
    drop(window.join(joining("desk", 1)));
    window.withdraw(&id("desk-1"));
    assert!(window.is_empty());
    assert!(!window.spent());
    tokio::time::advance(WINDOW).await;
    assert!(window.spent());
    drop(window.join(joining("laptop", 1)));
    assert!(!window.spent(), "it has a bid to decide");
}
