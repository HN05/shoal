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
