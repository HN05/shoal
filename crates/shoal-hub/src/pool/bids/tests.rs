use shoal_ids::member_ids::MemberId;
use shoal_protocol::{hub::pool::BidOutcome, placement::snapshot::Capacity};
use shoal_schedule::placement::pool::Bid;
use tokio::{sync::oneshot, time::Instant};

use super::Window;

fn bid(machine: &str) -> Bid {
    Bid {
        machine: machine.to_owned().into(),
        capacity: Capacity::default(),
        displaces: false,
        seed_delay: None,
        now: false,
    }
}

fn bidders(window: &Window) -> Vec<&MemberId> {
    window.bids.iter().map(|(bid, _)| &bid.machine).collect()
}

#[test]
fn a_withdrawn_bid_leaves_the_window_and_its_waiting_call_loses() {
    let (sender, mut outcome) = oneshot::channel();
    let mut window = Window {
        opened: Instant::now(),
        bids: vec![(bid("desk"), Some(sender)), (bid("laptop"), None)],
    };
    let desk: MemberId = "desk".to_owned().into();
    assert!(!window.withdraw(&desk), "the laptop's bid stays");
    assert_eq!(bidders(&window), [&MemberId::from("laptop".to_owned())]);
    assert!(matches!(outcome.try_recv(), Ok(BidOutcome::Lost)));
    let laptop: MemberId = "laptop".to_owned().into();
    assert!(window.withdraw(&laptop), "no bid is left");
}
