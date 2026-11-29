use shoal_protocol::hub::availability::{Availability, AvailabilityReason, Classified};

use super::*;
use crate::stand_in::{self, StandIn};

#[test]
fn walking_away_and_a_low_battery_put_only_an_intermittent_machine_at_risk() {
    let walked_away = Causes {
        walked_away: true,
        ..Causes::default()
    };
    let low_battery = Causes {
        low_battery: true,
        ..Causes::default()
    };
    for causes in [walked_away, low_battery] {
        assert!(causes.at_risk(true));
        assert!(!causes.at_risk(false));
    }
    let going = Causes {
        going: true,
        ..Causes::default()
    };
    assert!(going.at_risk(true) && going.at_risk(false));
    assert!(!Causes::default().at_risk(true));
}

/// A hub's daemon, told that its machine is `availability`.
async fn machine(root: &tempfile::TempDir, availability: Availability) -> std::sync::Arc<Hub> {
    let hub = stand_in::hub(root, Default::default()).await;
    hub.member.told(Classified {
        availability,
        reason: AvailabilityReason::Set,
    });
    hub
}

#[tokio::test]
async fn an_intermittent_machine_is_at_risk_while_its_user_is_away() {
    let root = tempfile::tempdir().unwrap();
    let laptop = machine(&root, Availability::Intermittent).await;
    laptop.walked_away(true);
    assert!(laptop.at_risk());
    laptop.walked_away(false);
    assert!(!laptop.at_risk());
    let root = tempfile::tempdir().unwrap();
    let server = machine(&root, Availability::AlwaysOn).await;
    server.walked_away(true);
    assert!(!server.at_risk());
}

#[tokio::test]
async fn a_machine_is_at_risk_until_it_wakes_or_its_shutdown_is_cancelled() {
    let root = tempfile::tempdir().unwrap();
    let server = machine(&root, Availability::AlwaysOn).await;
    server.change_risk(|causes| causes.going = true);
    assert!(server.at_risk());
    server.woke();
    assert!(!server.at_risk());
    server.change_risk(|causes| causes.going = true);
    server.stay(&StandIn::default()).await;
    assert!(!server.at_risk());
}
