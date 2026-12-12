use std::time::Duration;

use shoal_ids::space_ids::SpaceId;

use super::*;
use crate::packages::{
    dark::{PlannedRestart, ProvenRefusals, dark_at, refusals},
    tests::hub,
};
use crate::stand_in::StandIn;

fn at(seconds: i64) -> UnixTime {
    UnixTime::from_seconds(seconds)
}

fn moment(now: UnixTime) -> Moment {
    Moment {
        now,
        listening_since: UnixTime::EPOCH,
    }
}

fn laptop() -> MemberId {
    MemberId::from("laptop".to_owned())
}

/// A laptop whose link ended at 50, proven refused at risk at 100, and
/// away for a restart it dropped at 200 at risk, as `restart` says.
fn refused(restart: bool) -> StoredMember {
    StoredMember {
        last_seen: Some(at(50)),
        refused: Some(ProvenRefusals {
            last_at: at(100),
            at_risk: true,
        }),
        restart: restart.then_some(PlannedRestart::Away {
            since: at(190),
            dropped_at: at(200),
            at_risk: true,
        }),
        ..StoredMember::new("laptop", at(1))
    }
}

#[test]
fn a_silent_member_goes_dark_once_from_the_start_of_its_silence() {
    let late = moment(at(10_000));
    let refusals = Darkening {
        at: at(100),
        unsent: Unsent::Since(Some(at(50))),
    };
    assert_eq!(dark_since(&refused(false), late), Some(refusals));
    let restart = Darkening {
        at: at(200),
        unsent: Unsent::Reported,
    };
    assert_eq!(dark_since(&refused(true), late), Some(restart));
    let dark = StoredMember {
        dark_at: Some(at(300)),
        ..refused(true)
    };
    assert_eq!(dark_since(&dark, late), None);
    let quiet = StoredMember::new("laptop", at(1));
    assert_eq!(dark_since(&quiet, late), None);
}

#[test]
fn the_hub_listens_anew_after_a_gap_between_its_looks() {
    let first = Listening::looks(None, at(1_000));
    assert_eq!(first.moment().listening_since, at(1_000));
    let next = Listening::looks(Some(first), at(1_060));
    assert_eq!(
        (next.moment().now, next.moment().listening_since),
        (at(1_060), at(1_000))
    );
    let woke = at(1_060) + DEAF_GAP;
    let after_sleep = Listening::looks(Some(next), woke);
    assert_eq!(after_sleep.moment().listening_since, woke);
}

fn lag(space: &str, since: Option<i64>) -> Lagging {
    Lagging {
        space: SpaceId::from(space.to_owned()),
        since: since.map(at),
    }
}

fn spaces() -> Vec<SpaceId> {
    ["current", "lagging", "unknown"]
        .map(|space| SpaceId::from(space.to_owned()))
        .to_vec()
}

#[test]
fn a_member_refused_lags_from_its_link_s_end_at_the_latest() {
    let reported = vec![lag("lagging", Some(30)), lag("unknown", None)];
    let since = |unsent| lagging(reported.clone(), spaces(), unsent);
    assert_eq!(since(Unsent::Reported), reported);
    assert_eq!(
        since(Unsent::Since(Some(at(50)))),
        vec![
            lag("current", Some(50)),
            lag("lagging", Some(30)),
            lag("unknown", None)
        ]
    );
    assert_eq!(
        since(Unsent::Since(None)),
        vec![
            lag("current", None),
            lag("lagging", None),
            lag("unknown", None)
        ]
    );
}

/// Record that the laptop proved its key in answer to a refusal at `at`,
/// as its last report said it was `at_risk` or not.
async fn hear_refused(hub: &Hub, at: UnixTime, at_risk: bool) {
    (hub.store)
        .write(move |tx| refusals::hear(tx, &laptop(), at, at_risk))
        .await
        .unwrap();
}

#[tokio::test]
async fn a_machine_back_only_through_refusals_goes_dark_again_once_they_stop() {
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root, "", &["laptop"]).await;
    let quiet = (Vec::new(), Vec::new());
    hub.hear_going_dark(&laptop(), quiet).await.unwrap();
    hear_refused(&hub, at(1_000), false).await;
    hear_refused(&hub, at(1_500), false).await;
    assert_eq!(dark_at(&hub.store.state(), &laptop()), None);

    let daemon = StandIn::default();
    let silent = at(1_500) + refusals::SILENCE;
    let before = moment(silent - Duration::from_secs(1));
    hub.darken_silent_machines(&daemon, before).await.unwrap();
    assert_eq!(dark_at(&hub.store.state(), &laptop()), None);
    hub.darken_silent_machines(&daemon, moment(silent))
        .await
        .unwrap();

    let state = hub.store.state();
    let stored = record::stored(&state, &laptop()).unwrap();
    assert_eq!((stored.dark_at, stored.refused), (Some(at(1_500)), None));
}

#[tokio::test]
async fn a_machine_refused_out_of_risk_never_goes_dark() {
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root, "", &["laptop"]).await;
    hear_refused(&hub, at(1_000), false).await;

    let later = moment(at(1_000) + refusals::SILENCE + refusals::SILENCE);
    hub.darken_silent_machines(&StandIn::default(), later)
        .await
        .unwrap();

    assert_eq!(dark_at(&hub.store.state(), &laptop()), None);
}

#[tokio::test]
async fn a_link_that_opens_ends_the_refusals() {
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root, "", &["laptop"]).await;
    hear_refused(&hub, at(1_000), true).await;

    hub.hear_back(&laptop()).await;

    let state = hub.store.state();
    assert_eq!(record::stored(&state, &laptop()).unwrap().refused, None);
}

mod properties;
