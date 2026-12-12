use super::*;

#[test]
fn arbitration_drops_only_bids_for_older_blockers() {
    let pending = |name: &str, revision| {
        let (sender, result) = oneshot::channel();
        let bid = Bid {
            machine: name.to_owned().into(),
            capacity: Default::default(),
            displaces: false,
            seed_delay: None,
        };
        (
            Pending {
                bid,
                revision,
                sender: Some(sender),
            },
            result,
        )
    };
    let (old, mut lost) = pending("old", 1);
    let (new, _answer) = pending("new", 2);
    let mut window = Window {
        opened: Instant::now(),
        bids: vec![old, new],
    };
    reject_ineligible(&mut window, 2, None);
    assert!(matches!(lost.try_recv().unwrap(), BidOutcome::Lost));
    assert_eq!(window.bids.len(), 1);
    assert_eq!(window.bids[0].bid.machine.as_str(), "new");
}

fn bid(machine: &str) -> Bid {
    Bid {
        machine: machine.to_owned().into(),
        capacity: Default::default(),
        displaces: false,
        seed_delay: None,
    }
}

fn bidders(window: &Window) -> Vec<&MemberId> {
    window
        .bids
        .iter()
        .map(|pending| &pending.bid.machine)
        .collect()
}

#[test]
fn a_withdrawn_bid_leaves_the_window_and_its_waiting_call_loses() {
    let (sender, mut outcome) = oneshot::channel();
    let pending = |machine, sender| Pending {
        bid: bid(machine),
        revision: 1,
        sender,
    };
    let mut window = Window {
        opened: Instant::now(),
        bids: vec![pending("desk", Some(sender)), pending("laptop", None)],
    };
    let desk: MemberId = "desk".to_owned().into();
    assert!(!window.withdraw(&desk), "the laptop's bid stays");
    assert_eq!(bidders(&window), [&MemberId::from("laptop".to_owned())]);
    assert!(matches!(outcome.try_recv(), Ok(BidOutcome::Lost)));
    let laptop: MemberId = "laptop".to_owned().into();
    assert!(window.withdraw(&laptop), "no bid is left");
}
