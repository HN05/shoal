use shoal_core::config::Config;
use shoal_protocol::test_support::pooled_task;

use super::*;
use crate::{pool::records, stand_in};

#[test]
fn arbitration_drops_only_bids_for_older_blockers() {
    let mut window = Window::opened_now();
    let mut lost = window.join(bid("old"), 1, Some(1));
    drop(window.join(bid("new"), 2, Some(1)));
    assert!(!reject_ineligible(&mut window, 2, None));
    assert!(matches!(lost.try_recv().unwrap(), BidOutcome::Lost));
    let machines: Vec<_> = window.bids().into_iter().map(|bid| bid.machine).collect();
    assert_eq!(machines, [MemberId::from("new".to_owned())]);
}

fn bid(machine: &str) -> Bid {
    Bid {
        machine: machine.to_owned().into(),
        capacity: Default::default(),
        displaces: false,
        seed_delay: None,
    }
}

/// A window with a pending bid of each of `machines`, on `link`.
fn window(machines: &[&str], link: u64) -> Window {
    let mut window = Window::opened_now();
    for machine in machines {
        drop(window.join(bid(machine), 0, Some(link)));
        window.unanswered(&(*machine).to_owned().into());
    }
    window
}

/// The machines whose bids the window of `space` keeps.
async fn kept(hub: &Hub, space: &SpaceId) -> Vec<MemberId> {
    let windows = hub.bids.0.lock().await;
    let window = windows.get(space).into_iter();
    window
        .flat_map(Window::bids)
        .map(|bid| bid.machine)
        .collect()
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
    let window = window(&["desk", "laptop"], 1);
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
async fn a_link_that_ends_takes_the_bids_that_came_on_it() {
    let root = tempfile::tempdir().unwrap();
    let config = Config::from_toml("[machine.hub]\nenabled = true\n").unwrap();
    let hub = stand_in::hub(&root, config).await;
    let (shared, alone): (SpaceId, SpaceId) =
        ("shared".to_owned().into(), "alone".to_owned().into());
    let reconnected = "reconnected".to_owned().into();
    {
        let mut windows = hub.bids.0.lock().await;
        windows.insert(shared.clone(), window(&["desk", "laptop"], 1));
        windows.insert(alone.clone(), window(&["desk"], 1));
        windows.insert(reconnected, window(&["desk"], 2));
    }
    hub.withdraw_link_bids(&"desk".to_owned().into(), 1).await;
    let laptop: MemberId = "laptop".to_owned().into();
    assert_eq!(kept(&hub, &shared).await, [laptop]);
    let windows = hub.bids.0.lock().await;
    assert!(!windows.contains_key(&alone), "an emptied window closes");
    assert_eq!(windows.len(), 2, "the bid desk made on its new link stays");
}

#[tokio::test]
async fn a_bid_whose_link_is_no_longer_open_joins_no_window() {
    let root = tempfile::tempdir().unwrap();
    let config = Config::from_toml("[machine.hub]\nenabled = true\n").unwrap();
    let hub = stand_in::hub(&root, config).await;
    let space: SpaceId = "pooled".to_owned().into();
    let ended = hub.join_window(&space, 0, (bid("desk"), Some(1))).await;
    assert!(ended.is_none(), "desk has no open link");
    assert!(!hub.bids.0.lock().await.contains_key(&space));
    let own = hub.join_window(&space, 0, (bid("hub"), None)).await;
    assert!(own.is_some(), "the hub's own bid needs no link");
}

#[tokio::test]
async fn the_hubs_own_bids_go_once_its_role_ends() {
    let root = tempfile::tempdir().unwrap();
    let config = Config::from_toml("[machine.hub]\nenabled = true\n").unwrap();
    let hub = stand_in::hub(&root, config).await;
    let (shared, own): (SpaceId, SpaceId) = ("shared".to_owned().into(), "own".to_owned().into());
    {
        let mut windows = hub.bids.0.lock().await;
        let mut both = window(&["desk"], 1);
        drop(both.join(bid("hub"), 0, None));
        windows.insert(shared.clone(), both);
        let mut alone = Window::opened_now();
        drop(alone.join(bid("hub"), 0, None));
        windows.insert(own.clone(), alone);
    }
    hub.withdraw_own_bids().await;
    let desk: MemberId = "desk".to_owned().into();
    assert_eq!(kept(&hub, &shared).await, [desk]);
    assert!(
        !hub.bids.0.lock().await.contains_key(&own),
        "an emptied window closes"
    );
}
