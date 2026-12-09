use std::time::Duration;

use serde_json::json;
use shoal_ids::member_ids::MemberId;
use shoal_protocol::{
    hub::link::{HubVersion, Updates},
    protocol::VERSION,
};
use tokio::time::Instant;

use super::{
    ALERT_EVERY, FOLLOW_GRACE, OWN_VERSION, RefusalAlerts, advice, claimed_version, same_release,
};
use crate::{
    identity::{nonce, verify},
    stand_in::{self, StandIn},
};

#[tokio::test(start_paused = true)]
async fn the_hub_alerts_to_each_refused_member_at_most_once_a_while() {
    let alerts = RefusalAlerts::default();
    let member = MemberId::generate();
    let now = Duration::ZERO;
    assert!(alerts.due(None, now, None));
    assert!(!alerts.due(None, now, None));
    assert!(alerts.due(Some(member.clone()), now, None));
    assert!(!alerts.due(Some(member.clone()), now, None));
    tokio::time::advance(ALERT_EVERY).await;
    assert!(alerts.due(None, now, None));
    assert!(alerts.due(Some(member), now, None));
}

#[tokio::test(start_paused = true)]
async fn a_member_that_follows_the_hub_alerts_only_once_it_did_not_for_a_while() {
    let alerts = RefusalAlerts::default();
    let member = Some(MemberId::generate());
    assert!(!alerts.due(member.clone(), FOLLOW_GRACE, None));
    tokio::time::advance(FOLLOW_GRACE).await;
    assert!(alerts.due(member.clone(), FOLLOW_GRACE, None));
    // Taken, it is refused afresh after the next update.
    alerts.taken(member.as_ref().unwrap());
    assert!(!alerts.due(member, FOLLOW_GRACE, None));
}

#[tokio::test(start_paused = true)]
async fn a_member_refused_within_its_planned_restart_s_window_counts_from_its_end() {
    let alerts = RefusalAlerts::default();
    let member = Some(MemberId::generate());
    let window = Duration::from_secs(600);
    let until = Some(Instant::now() + window);
    assert!(!alerts.due(member.clone(), Duration::ZERO, until));
    tokio::time::advance(window + FOLLOW_GRACE - Duration::from_secs(1)).await;
    assert!(!alerts.due(member.clone(), FOLLOW_GRACE, until));
    tokio::time::advance(Duration::from_secs(1)).await;
    assert!(alerts.due(member, FOLLOW_GRACE, until));
}

#[test]
fn the_alert_names_the_update_by_how_the_member_updates() {
    let follows = advice(Updates::Follows, false);
    assert_eq!(follows.grace, FOLLOW_GRACE);
    assert!(
        follows.update.contains(&format!("--version {OWN_VERSION}")),
        "{}",
        follows.update
    );
    let homebrew = advice(Updates::Homebrew, false);
    assert_eq!(homebrew.grace, Duration::ZERO);
    assert!(
        homebrew.update.contains("brew upgrade"),
        "{}",
        homebrew.update
    );
    let update = advice(Updates::Manual, false).update;
    assert!(
        update.contains(&format!("--version {OWN_VERSION}")),
        "{update}"
    );
    let update = advice(Updates::Homebrew, true).update;
    assert!(update.contains("shoal update on the hub"), "{update}");
}

#[test]
fn a_claimed_version_stays_short_and_printable() {
    let version = |text: &str| claimed_version(&json!({ "version": text }));
    assert_eq!(version("0.18.1"), "0.18.1");
    assert_eq!(version("0.1\u{1b}[2J\n"), "0.12J");
    assert!(version(&"9".repeat(1000)).len() <= 32);
    assert_eq!(claimed_version(&json!({})), "of another release");
}

#[test]
fn the_hub_takes_only_its_own_release() {
    let opening = |version: &str| json!({ "version": version });
    assert!(same_release(VERSION, &opening(OWN_VERSION)));
    assert!(!same_release(VERSION, &opening("0.0.1")));
    assert!(!same_release(VERSION + 1, &opening(OWN_VERSION)));
}

#[tokio::test]
async fn the_hub_signs_its_version_over_the_refused_members_nonce() {
    let root = tempfile::tempdir().unwrap();
    let hub = stand_in::hub(&root, shoal_core::config::Config::from_toml("").unwrap()).await;
    let (theirs, other) = (nonce(), nonce());
    let opening = json!({ "version": "0.0.1", "nonce": theirs });
    let refusal = hub
        .refuse_version(&StandIn::default(), &opening, VERSION)
        .await;
    let signed = refusal.version.unwrap();
    assert_eq!(signed.version, OWN_VERSION);
    assert_eq!(signed.key, hub.hub_identity().await.unwrap().public);
    assert_eq!(
        signed.schema,
        shoal_store::state_version(crate::migrations::TESTED)
    );
    let checks = |nonce| {
        verify(
            &signed.key,
            &HubVersion::signed(OWN_VERSION, signed.schema, nonce),
            &signed.signature,
        )
    };
    assert!(checks(&theirs));
    assert!(!checks(&other));
    assert!(
        refusal
            .message
            .contains(&format!("--version {OWN_VERSION}")),
        "{}",
        refusal.message
    );
}
