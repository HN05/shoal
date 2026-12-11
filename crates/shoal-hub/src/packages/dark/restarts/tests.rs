use shoal_protocol::{hub::directory::Report, placement::snapshot::Capacity};

use super::*;
use crate::{
    multiplex::End,
    packages::{dark::silence::Moment, tests::hub},
    stand_in::StandIn,
};

fn at(seconds: i64) -> UnixTime {
    UnixTime::from_seconds(seconds)
}

/// The moment `now` of a hub that has been the hub since long before.
fn moment(now: UnixTime) -> Moment {
    Moment {
        now,
        listening_since: UnixTime::EPOCH,
    }
}

fn away(at_risk: bool) -> PlannedRestart {
    PlannedRestart::Away {
        since: at(90),
        dropped_at: at(100),
        at_risk,
    }
}

#[test]
fn a_restart_counts_as_going_dark_from_its_drop_once_its_window_ended_at_risk() {
    let ends = at(100) + WINDOW;
    assert_eq!(away(true).window_ends(), Some(ends));
    assert_eq!(away(true).dark_at(ends - Duration::from_secs(1)), None);
    assert_eq!(away(true).dark_at(ends), Some(at(100)));
    assert_eq!(away(false).dark_at(ends), None);
    let announced = PlannedRestart::Announced { since: at(90) };
    assert_eq!(announced.window_ends(), None);
    assert_eq!(announced.dark_at(ends), None);
}

#[test]
fn a_restart_away_keeps_its_first_drop() {
    assert_eq!(away(true).dropped(at(500), false), away(true));
}

/// A hub whose machine `laptop` last reported that it was `at_risk`.
async fn hub_with_laptop(root: &tempfile::TempDir, at_risk: bool) -> std::sync::Arc<Hub> {
    let hub = hub(root, "", &["laptop"]).await;
    let changes = Report::Changes {
        changed: Vec::new(),
        removed: Vec::new(),
    };
    let capacity = Capacity {
        at_risk,
        ..Capacity::default()
    };
    (hub.capacities).keep((&laptop(), Some(1)), &changes, Some(capacity), None);
    hub
}

fn laptop() -> MemberId {
    MemberId::from("laptop".to_owned())
}

#[tokio::test]
async fn a_machine_that_restarts_at_risk_is_dark_only_once_its_window_ended() {
    let root = tempfile::tempdir().unwrap();
    let hub = hub_with_laptop(&root, true).await;
    hub.hear_restarting(&laptop()).await.unwrap();
    (hub.hear_link_end(&StandIn::default(), &laptop(), &End::Closed)).await;
    let restart = of(&hub.store.state(), &laptop());
    let Some(PlannedRestart::Away { dropped_at, .. }) = restart else {
        panic!("the drop after the notice left {restart:?}");
    };
    let daemon = StandIn::default();
    let before = dropped_at + WINDOW - Duration::from_secs(1);
    hub.darken_silent_machines(&daemon, moment(before))
        .await
        .unwrap();
    assert_eq!(super::super::dark_at(&hub.store.state(), &laptop()), None);
    hub.darken_silent_machines(&daemon, moment(dropped_at + WINDOW))
        .await
        .unwrap();
    let dark = super::super::dark_at(&hub.store.state(), &laptop());
    assert_eq!(dark, Some(dropped_at));
    hub.hear_back(&laptop()).await;
    let state = hub.store.state();
    assert_eq!(
        (
            super::super::dark_at(&state, &laptop()),
            of(&state, &laptop())
        ),
        (None, None)
    );
}

#[tokio::test]
async fn a_machine_that_restarts_out_of_risk_never_goes_dark() {
    let root = tempfile::tempdir().unwrap();
    let hub = hub_with_laptop(&root, false).await;
    hub.hear_restarting(&laptop()).await.unwrap();
    (hub.hear_link_end(&StandIn::default(), &laptop(), &End::Closed)).await;
    let later = UnixTime::now() + WINDOW + WINDOW;
    hub.darken_silent_machines(&StandIn::default(), moment(later))
        .await
        .unwrap();
    assert_eq!(super::super::dark_at(&hub.store.state(), &laptop()), None);
}

#[tokio::test]
async fn a_machine_the_hub_switches_is_away_for_a_planned_restart_from_then() {
    let root = tempfile::tempdir().unwrap();
    let hub = hub_with_laptop(&root, true).await;
    let before = UnixTime::now();

    hub.hear_switching(&[laptop()]).await.unwrap();

    let restart = of(&hub.store.state(), &laptop());
    let Some(PlannedRestart::Away {
        dropped_at,
        at_risk: true,
        ..
    }) = restart
    else {
        panic!("the switch left {restart:?}");
    };
    assert!(dropped_at >= before);
    let daemon = StandIn::default();
    let within = dropped_at + WINDOW - Duration::from_secs(1);
    hub.darken_silent_machines(&daemon, moment(within))
        .await
        .unwrap();
    assert_eq!(super::super::dark_at(&hub.store.state(), &laptop()), None);
}
