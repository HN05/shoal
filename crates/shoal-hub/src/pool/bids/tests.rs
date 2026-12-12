use shoal_core::config::Config;
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::{
    hub::pool::BidOutcome, placement::snapshot::Capacity, test_support::pooled_task,
};
use shoal_schedule::placement::pool::Bid;
use tokio::{sync::oneshot, time::Instant};

use super::Window;
use crate::{Hub, pool::records, stand_in, time::UnixTime};

fn bid(machine: &str) -> Bid {
    Bid {
        machine: machine.to_owned().into(),
        capacity: Capacity::default(),
        displaces: false,
        seed_delay: None,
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

/// The machines whose bids the window of `space` keeps.
async fn kept(hub: &Hub, space: &SpaceId) -> Vec<MemberId> {
    let windows = hub.bids.0.lock().await;
    let window = windows.get(space).into_iter();
    window.flat_map(bidders).cloned().collect()
}

async fn stop(hub: &Hub, space: &SpaceId, stopped: bool) {
    let space = space.clone();
    (hub.store)
        .write(move |tx| Ok(records::set_stopped(tx, &space, stopped)))
        .await
        .unwrap();
}

#[tokio::test]
async fn bids_kept_pending_on_a_stopped_start_win_nothing_once_it_resumes() {
    let root = tempfile::tempdir().unwrap();
    let config = Config::from_toml("[machine.hub]\nenabled = true\n").unwrap();
    let hub = stand_in::hub(&root, config).await;
    let task = pooled_task("pooled", 7, "laptop", (None, 10));
    let space = task.space.clone();
    let sender = hub.own_member().await.unwrap();
    (hub.store)
        .write(move |tx| records::put(tx, &sender, &task, UnixTime::from_seconds(10)))
        .await
        .unwrap();
    let window = Window {
        opened: Instant::now(),
        bids: vec![(bid("desk"), None), (bid("laptop"), None)],
    };
    hub.bids.0.lock().await.insert(space.clone(), window);
    stop(&hub, &space, true).await;
    let (desk, laptop): (MemberId, MemberId) =
        ("desk".to_owned().into(), "laptop".to_owned().into());
    let settled = hub.settled_bid(&desk, &space).await.unwrap();
    assert!(matches!(settled, Some(BidOutcome::Lost)), "{settled:?}");
    assert_eq!(kept(&hub, &space).await, std::slice::from_ref(&laptop));
    hub.settled_bid(&laptop, &space).await.unwrap();
    assert_eq!(kept(&hub, &space).await, Vec::<MemberId>::new());
    stop(&hub, &space, false).await;
    let settled = hub.settled_bid(&desk, &space).await.unwrap();
    assert!(
        settled.is_none(),
        "the resumed start takes bids: {settled:?}"
    );
}

#[tokio::test]
async fn a_machine_whose_link_ends_keeps_no_bid() {
    let root = tempfile::tempdir().unwrap();
    let config = Config::from_toml("[machine.hub]\nenabled = true\n").unwrap();
    let hub = stand_in::hub(&root, config).await;
    let (shared, alone): (SpaceId, SpaceId) =
        ("shared".to_owned().into(), "alone".to_owned().into());
    let window = |machines: &[&str]| Window {
        opened: Instant::now(),
        bids: machines
            .iter()
            .map(|machine| (bid(machine), None))
            .collect(),
    };
    {
        let mut windows = hub.bids.0.lock().await;
        windows.insert(shared.clone(), window(&["desk", "laptop"]));
        windows.insert(alone.clone(), window(&["desk"]));
    }
    hub.withdraw_bids_of(&"desk".to_owned().into()).await;
    let laptop: MemberId = "laptop".to_owned().into();
    assert_eq!(kept(&hub, &shared).await, [laptop]);
    assert!(
        !hub.bids.0.lock().await.contains_key(&alone),
        "an emptied window closes"
    );
}
