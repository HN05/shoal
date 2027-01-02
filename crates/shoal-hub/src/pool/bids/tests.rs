use shoal_core::config::Config;
use shoal_protocol::test_support::pooled_task;
use shoal_schedule::placement::pool::Bid;

use super::*;
use crate::{
    pool::records,
    stand_in::{self, StandIn},
};

/// The bid `<machine>-<link>` of `machine`, which came on `link`, or its own
/// as the hub.
fn joining(machine: &str, link: Option<u64>) -> Joining {
    let on = link.map_or_else(|| "own".to_owned(), |link| link.to_string());
    Joining {
        id: BidId::from(format!("{machine}-{on}")),
        bid: Bid {
            machine: machine.to_owned().into(),
            capacity: Default::default(),
            seed_delay: None,
        },
        revision: 0,
        link,
    }
}

fn window(machines: &[&str], link: u64) -> Window {
    let mut window = Window::opened_now();
    for machine in machines {
        drop(window.join(joining(machine, Some(link))));
    }
    window
}

/// The machines whose bids the window of `space` keeps.
async fn kept(hub: &Hub, space: &SpaceId) -> Vec<MemberId> {
    let open = hub.bids.0.lock().await;
    let window = open.windows.get(space).into_iter();
    window
        .flat_map(Window::bids)
        .map(|bid| bid.machine)
        .collect()
}

async fn open(hub: &Hub, space: &SpaceId, window: Window) {
    hub.bids
        .0
        .lock()
        .await
        .windows
        .insert(space.clone(), window);
}

async fn hub(root: &tempfile::TempDir) -> std::sync::Arc<Hub> {
    let config = Config::from_toml("[machine.hub]\nenabled = true\n").unwrap();
    stand_in::hub(root, config).await
}

async fn pool(hub: &Hub, space: &str) -> SpaceId {
    let task = pooled_task(space, 7, "laptop", (None, 10));
    let space = task.space.clone();
    let sender = hub.own_member().await.unwrap();
    (hub.store)
        .write(move |tx| records::put(tx, &sender, &task, UnixTime::from_seconds(10)))
        .await
        .unwrap();
    space
}

#[test]
fn arbitration_drops_only_bids_for_older_blockers() {
    let mut window = Window::opened_now();
    let of = |machine, revision| Joining {
        revision,
        ..joining(machine, Some(1))
    };
    let mut lost = window.join(of("old", 1));
    drop(window.join(of("new", 2)));
    reject_ineligible(&mut window, 2, None);
    assert!(matches!(lost.try_recv().unwrap(), BidOutcome::Lost));
    let machines: Vec<_> = window.bids().into_iter().map(|bid| bid.machine).collect();
    assert_eq!(machines, [MemberId::from("new".to_owned())]);
}

async fn stop(hub: &Hub, space: &SpaceId, stopped: bool) {
    let space = space.clone();
    (hub.store)
        .write(move |tx| Ok(records::set_stopped(tx, &space, stopped)))
        .await
        .unwrap();
}

#[tokio::test]
async fn the_bids_on_a_stopped_start_lose_and_win_nothing_once_it_resumes() {
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root).await;
    let space = pool(&hub, "pooled").await;
    open(&hub, &space, window(&["desk", "laptop"], 1)).await;
    stop(&hub, &space, true).await;
    let daemon = StandIn::default();
    hub.arbitrate_bids(&daemon, &space).await.unwrap();
    assert_eq!(kept(&hub, &space).await, Vec::<MemberId>::new());
    stop(&hub, &space, false).await;
    hub.arbitrate_bids(&daemon, &space).await.unwrap();
    assert!(
        hub.pool_entry(&space)
            .await
            .unwrap()
            .unwrap()
            .grant
            .is_none()
    );
}

#[tokio::test]
async fn a_link_that_ends_takes_the_bids_that_came_on_it() {
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root).await;
    let [shared, reconnected] = ["shared", "reconnected"].map(|id| SpaceId::from(id.to_owned()));
    open(&hub, &shared, window(&["desk", "laptop"], 1)).await;
    open(&hub, &reconnected, window(&["desk"], 2)).await;
    let [desk, laptop] = ["desk", "laptop"].map(|id| MemberId::from(id.to_owned()));
    hub.withdraw_link_bids(&desk, 1).await;
    assert_eq!(kept(&hub, &shared).await, [laptop]);
    assert_eq!(kept(&hub, &reconnected).await, [desk]);
}

#[tokio::test]
async fn a_bid_whose_link_is_no_longer_open_joins_no_window() {
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root).await;
    let space: SpaceId = "pooled".to_owned().into();
    let ended = hub.join_window(&space, joining("desk", Some(1))).await;
    assert!(ended.is_none(), "desk has no open link");
    assert!(!hub.bids.0.lock().await.windows.contains_key(&space));
    let own = hub.join_window(&space, joining("hub", None)).await;
    assert!(own.is_some(), "the hub's own bid needs no link");
}

#[tokio::test]
async fn a_bid_that_comes_after_its_withdrawal_is_refused_once() {
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root).await;
    let desk: MemberId = "desk".to_owned().into();
    let space: SpaceId = "pooled".to_owned().into();
    let late = joining("desk", Some(1)).id;
    hub.withdraw_bid((&desk, Some(1)), &space, Some(&late))
        .await;
    let mut open = hub.bids.0.lock().await;
    let newer = joining("desk", Some(2)).id;
    assert!(!open.take_withdrawn(&desk, Some(1), &newer));
    assert!(open.take_withdrawn(&desk, Some(1), &late));
    assert!(!open.take_withdrawn(&desk, Some(1), &late));
}

#[tokio::test]
async fn an_ended_link_takes_the_withdrawals_that_waited_on_it() {
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root).await;
    let desk: MemberId = "desk".to_owned().into();
    let space: SpaceId = "pooled".to_owned().into();
    let late = joining("desk", Some(1)).id;
    hub.withdraw_bid((&desk, Some(1)), &space, Some(&late))
        .await;
    hub.withdraw_link_bids(&desk, 1).await;
    assert!(hub.bids.0.lock().await.withdrawn.is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_later_bid_keeps_the_deadline_the_first_one_set() {
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root).await;
    let space: SpaceId = "pooled".to_owned().into();
    let first = hub.join_window(&space, joining("hub", None)).await;
    let (_, opened) = first.unwrap();
    hub.withdraw_own_bids().await;
    tokio::time::advance(WINDOW / 2).await;
    let again = hub.join_window(&space, joining("hub", None)).await;
    assert_eq!(again.unwrap().1, opened, "a retry opens no other window");
    hub.withdraw_own_bids().await;
    tokio::time::advance(WINDOW / 2).await;
    let next = hub.join_window(&space, joining("hub", None)).await;
    assert_eq!(next.unwrap().1, opened + WINDOW, "the first one closed");
}

#[tokio::test]
async fn the_hubs_own_bids_go_once_its_role_ends() {
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root).await;
    let shared: SpaceId = "shared".to_owned().into();
    let mut both = window(&["desk"], 1);
    drop(both.join(joining("hub", None)));
    open(&hub, &shared, both).await;
    hub.withdraw_own_bids().await;
    let desk: MemberId = "desk".to_owned().into();
    assert_eq!(kept(&hub, &shared).await, [desk]);
}

/// Two machines with room, the hub's seed warmer than the desktop's.
async fn contested_start(hub: &Hub, desktop: &MemberId) -> (SpaceId, Joining) {
    use shoal_protocol::{
        hub::{PublicKey, directory::Report},
        placement::snapshot::{AgentStart, Capacity, Registered, SeedDelay},
    };
    let own = hub.own_member().await.unwrap();
    let mut task = pooled_task("waiting", 7, "laptop", (None, 10));
    task.request.agent = Some(AgentStart {
        agent: Some("claude".into()),
        mode: Some("worker".into()),
        ..AgentStart::default()
    });
    let space = task.space.clone();
    let capacity = |member: &MemberId, seconds| {
        let delay = SeedDelay::new(std::time::Duration::from_secs(seconds));
        let capacity = Capacity {
            launches: stand_in::launching(&["claude"]),
            repositories: vec![Registered {
                origin: task.request.origin.clone().unwrap(),
                launches: stand_in::launching(&["claude"]),
                seed_delay: Some(delay),
                ..Registered::default()
            }],
            heavy_free: 1,
            ..Capacity::default()
        };
        hub.capacities.keep(
            (member, hub.links.token(member)),
            &Report::Whole(Vec::new()),
            Some(capacity.clone()),
            None,
        );
        Bid {
            machine: member.clone(),
            capacity,
            seed_delay: Some(delay),
        }
    };
    capacity(&own, 1219);
    let bid = capacity(desktop, 1933);
    (hub.store)
        .write(move |tx| {
            let key = PublicKey::try_from([1; 32].as_slice()).unwrap();
            crate::test_support::record_machine(tx, "desktop", &key.to_string())?;
            records::put(tx, &own, &task, UnixTime::from_seconds(10))
        })
        .await
        .unwrap();
    (
        space,
        Joining {
            id: BidId::generate(),
            bid,
            revision: 0,
            link: hub.links.token(desktop),
        },
    )
}

#[tokio::test(start_paused = true)]
async fn the_hub_decides_at_two_seconds_and_remembers_the_winning_attempt() {
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root).await;
    let desktop = MemberId::from("desktop".to_owned());
    let _link = hub.links.register(&desktop, "desktop").unwrap();
    let (space, joining) = contested_start(&hub, &desktop).await;
    let original = joining.id.clone();
    let daemon = StandIn::default();
    // Hold the paused clock still across the store thread's writes.
    let (still, held) = std::sync::mpsc::channel::<()>();
    tokio::task::spawn_blocking(move || held.recv());
    let mut bid = std::pin::pin!(hub.record_bid(&daemon, &space, joining));
    while kept(&hub, &space).await.is_empty() {
        assert!(futures_util::poll!(&mut bid).is_pending());
        tokio::task::yield_now().await;
    }
    tokio::time::advance(std::time::Duration::from_millis(1999)).await;
    assert!(futures_util::poll!(&mut bid).is_pending());
    assert!(
        hub.pool_entry(&space)
            .await
            .unwrap()
            .unwrap()
            .grant
            .is_none()
    );
    tokio::time::advance(std::time::Duration::from_millis(1)).await;
    let outcome = bid.await.unwrap();
    drop(still);
    assert!(matches!(outcome, BidOutcome::Won { bid: Some(id), .. } if id == original));
    let retry = Joining {
        id: BidId::generate(),
        ..self::joining("desktop", hub.links.token(&desktop))
    };
    let again = hub.record_bid(&daemon, &space, retry).await.unwrap();
    assert!(matches!(again, BidOutcome::Won { bid: Some(id), .. } if id == original));
}

#[tokio::test(start_paused = true)]
async fn the_hub_cannot_grant_a_withdrawn_bid_at_the_deadline() {
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root).await;
    let desktop = MemberId::from("desktop".to_owned());
    let _link = hub.links.register(&desktop, "desktop").unwrap();
    let (space, joining) = contested_start(&hub, &desktop).await;
    let id = joining.id.clone();
    let link = joining.link;
    let daemon = StandIn::default();
    let mut bid = std::pin::pin!(hub.record_bid(&daemon, &space, joining));
    while kept(&hub, &space).await.is_empty() {
        assert!(futures_util::poll!(&mut bid).is_pending());
        tokio::task::yield_now().await;
    }
    let withdrawn = hub
        .record_withdrawal((&desktop, link), &space, Some(&id))
        .await
        .unwrap();
    assert!(matches!(withdrawn, BidOutcome::Lost));
    assert!(matches!(bid.await.unwrap(), BidOutcome::Lost));
    tokio::time::advance(WINDOW).await;
    hub.arbitrate_bids(&daemon, &space).await.unwrap();
    assert!(
        hub.pool_entry(&space)
            .await
            .unwrap()
            .unwrap()
            .grant
            .is_none()
    );
}
