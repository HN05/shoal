use std::{sync::Arc, time::Duration};

use serde_json::json;
use shoal_ids::member_ids::MemberId;
use shoal_protocol::{
    hub::{
        Member, Nonce, Signature,
        link::{Frame, Hello, HubVersion, Intent, Joining, RefusalProof, Updates},
    },
    protocol::VERSION,
};
use tokio::time::Instant;

use super::{
    ALERT_EVERY, FOLLOW_GRACE, OWN_VERSION, RefusalAlerts, advice, claimed_version, same_release,
};
use crate::{
    Hub,
    accept::tests::hub_with_laptop,
    identity::{Identity, KeyPair, nonce, verify},
    members::{self, record},
    packages::dark::dark_at,
    sealing::Exchange,
    stand_in::{self, StandIn},
    transport::tests::pair,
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
        .await
        .refusal;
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

/// The hello of `member`, which runs Shoal 0.0.1.
fn hello_of(member: &MemberId) -> Hello {
    Hello {
        version: "0.0.1".into(),
        nonce: nonce(),
        exchange: Exchange::new().unwrap().public,
        instance: "laptop".into(),
        updates: Updates::Homebrew,
        intent: Intent::Connect {
            member: member.clone(),
        },
    }
}

/// The hub with the machine `laptop` joined, gone dark and announced a
/// restart, and the laptop's hello and key.
async fn dark_laptop(root: &tempfile::TempDir) -> (Arc<Hub>, Member, Hello, Identity) {
    let (hub, laptop, identity) = hub_with_laptop(root).await;
    hub.hear_restarting(&laptop.id).await.unwrap();
    let quiet = (Vec::new(), Vec::new());
    hub.hear_going_dark(&laptop.id, quiet).await.unwrap();
    let hello = hello_of(&laptop.id);
    (hub, laptop, hello, identity)
}

/// The hub refuses `hello` for its version; `answer` answers the refusal's
/// challenge, or closes the link without one.
async fn refuse(
    hub: &Arc<Hub>,
    hello: &Hello,
    answer: impl AsyncFnOnce(&Nonce) -> Option<Signature>,
) {
    let opening = serde_json::to_value(hello).unwrap();
    let daemon = StandIn::default();
    let refused = hub.refuse_version(&daemon, &opening, VERSION).await;
    let (ours, mut theirs) = pair();
    let refusing = tokio::spawn({
        let hub = hub.clone();
        async move { hub.refuse_release(ours, refused).await }
    });
    let Frame::Refused(refusal) = theirs.expect::<Frame>().await.unwrap() else {
        panic!("the hub sent something else than its refusal");
    };
    let challenge = refusal.challenge.expect("a challenge of a recorded member");
    match answer(&challenge).await {
        Some(signature) => {
            let proof = RefusalProof { signature };
            theirs.send_json_written(&proof).await.unwrap();
        }
        None => theirs.close().await,
    }
    tokio::time::timeout(stand_in::HANG, refusing)
        .await
        .unwrap()
        .unwrap();
}

/// Whether the hub records `member` as dark, whether it records its planned
/// restart, whether its proven refusals keep it at risk, none without them,
/// and the version it records it runs.
fn recorded(hub: &Hub, member: &MemberId) -> (bool, bool, Option<bool>, Option<String>) {
    let state = hub.store.state();
    let stored = record::stored(&state, member).unwrap();
    (
        dark_at(&state, member).is_some(),
        stored.restart.is_some(),
        stored.refused.map(|refused| refused.at_risk),
        stored.version.clone(),
    )
}

#[tokio::test]
async fn a_dark_member_refused_for_its_version_that_proves_its_key_is_back() {
    let root = tempfile::tempdir().unwrap();
    let (hub, laptop, hello, identity) = dark_laptop(&root).await;

    refuse(&hub, &hello, async |challenge| {
        let signed = RefusalProof::signed(&laptop.id, &hello.version, &hello.nonce, challenge);
        Some(identity.sign(&signed))
    })
    .await;

    let back = (false, false, Some(true), Some("0.0.1".to_owned()));
    assert_eq!(recorded(&hub, &laptop.id), back);
}

#[tokio::test]
async fn a_refusal_answered_with_another_key_changes_no_record() {
    let root = tempfile::tempdir().unwrap();
    let (hub, laptop, hello, _) = dark_laptop(&root).await;
    let other = Identity::new(&KeyPair::generate().unwrap()).unwrap();

    refuse(&hub, &hello, async |challenge| {
        let signed = RefusalProof::signed(&laptop.id, &hello.version, &hello.nonce, challenge);
        Some(other.sign(&signed))
    })
    .await;

    assert_eq!(recorded(&hub, &laptop.id), (true, true, None, None));
}

#[tokio::test]
async fn a_proof_over_another_challenge_changes_no_record() {
    let root = tempfile::tempdir().unwrap();
    let (hub, laptop, hello, identity) = dark_laptop(&root).await;

    refuse(&hub, &hello, async |_| {
        let signed = RefusalProof::signed(&laptop.id, &hello.version, &hello.nonce, &nonce());
        Some(identity.sign(&signed))
    })
    .await;

    assert_eq!(recorded(&hub, &laptop.id), (true, true, None, None));
}

#[tokio::test]
async fn a_revocation_before_the_proof_came_changes_no_record() {
    let root = tempfile::tempdir().unwrap();
    let (hub, laptop, hello, identity) = dark_laptop(&root).await;

    refuse(&hub, &hello, async |challenge| {
        let id = laptop.id.clone();
        (hub.store)
            .write(move |tx| members::revoke(tx, &id))
            .await
            .unwrap();
        let signed = RefusalProof::signed(&laptop.id, &hello.version, &hello.nonce, challenge);
        Some(identity.sign(&signed))
    })
    .await;

    assert_eq!(recorded(&hub, &laptop.id), (true, true, None, None));
}

#[tokio::test]
async fn a_refusal_left_unanswered_changes_no_record() {
    let root = tempfile::tempdir().unwrap();
    let (hub, laptop, hello, _) = dark_laptop(&root).await;

    refuse(&hub, &hello, async |_| None).await;

    assert_eq!(recorded(&hub, &laptop.id), (true, true, None, None));
}

#[tokio::test]
async fn the_hub_challenges_only_a_member_it_recorded_and_did_not_revoke() {
    let root = tempfile::tempdir().unwrap();
    let (hub, laptop, _) = hub_with_laptop(&root).await;
    let challenged = async |hello: &Hello| {
        let opening = serde_json::to_value(hello).unwrap();
        let daemon = StandIn::default();
        let refused = hub.refuse_version(&daemon, &opening, VERSION).await;
        refused.refusal.challenge.is_some()
    };

    assert!(challenged(&hello_of(&laptop.id)).await);
    assert!(!challenged(&hello_of(&MemberId::generate())).await);
    let joining = Hello {
        intent: Intent::Join(Joining {
            name: "desk".into(),
            key: Identity::new(&KeyPair::generate().unwrap()).unwrap().public,
        }),
        ..hello_of(&laptop.id)
    };
    assert!(!challenged(&joining).await);
    let id = laptop.id.clone();
    (hub.store)
        .write(move |tx| members::revoke(tx, &id))
        .await
        .unwrap();
    assert!(!challenged(&hello_of(&laptop.id)).await);
}
