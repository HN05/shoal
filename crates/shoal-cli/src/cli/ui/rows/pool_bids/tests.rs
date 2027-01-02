use shoal_protocol::{byte_counts::ByteCount, hub::Machine, state::QueueKind};

use super::*;

fn bid(number: u32, name: &str, job: Option<&str>, reserves: BidReservation) -> PoolBid {
    PoolBid {
        machine: Machine {
            id: "desk".to_owned().into(),
            name: "desk".into(),
        },
        elsewhere: false,
        kind: match job {
            Some(_) => QueueKind::Job,
            None => QueueKind::Launch,
        },
        space_id: name.to_owned().into(),
        number: number.into(),
        name: name.parse().unwrap(),
        job: job.map(str::to_owned),
        reserves,
        repository_id: None,
        repository: None,
    }
}

#[test]
fn bids_list_under_a_heading_with_their_machine_and_what_they_reserve() {
    let memory = ByteCount(4 << 30);
    let bids = [
        bid(
            154,
            "ci",
            Some("musl-tests"),
            BidReservation::Job { memory },
        ),
        bid(7, "docs", None, BidReservation::AgentSlot),
        bid(8, "plan", None, BidReservation::LightAgent),
    ];
    assert_eq!(
        pool_bid_lines(&bids, Palette::stdout(true)),
        [
            "Pool bids",
            "s154  ci    musl-tests  desk  reserves a job slot and 4.0 GiB",
            "s7    docs  launch      desk  reserves an agent slot",
            "s8    plan  launch      desk  light agent, reserves no slot",
        ]
    );
}

#[test]
fn no_bids_list_nothing() {
    assert!(pool_bid_lines(&[], Palette::stdout(true)).is_empty());
}
