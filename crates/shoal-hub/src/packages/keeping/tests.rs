use super::*;
use crate::packages::tests::{hub, kept, report, send, send_built, send_handed_over};

#[tokio::test]
async fn the_hub_keeps_the_latest_whole_package_of_a_space_its_machine_has() {
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root, "", &["laptop"]).await;
    report(&hub, "laptop", &["plan"]).await;
    send(&hub, "laptop", "plan", b"first").await.unwrap();
    send(&hub, "laptop", "plan", b"second").await.unwrap();
    assert_eq!(kept(&hub, "plan").as_deref(), Some(&b"second"[..]));
}

#[tokio::test]
async fn a_package_of_a_space_another_machine_has_is_refused() {
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root, "", &["laptop", "desk"]).await;
    report(&hub, "desk", &["plan"]).await;
    report(&hub, "laptop", &["plan"]).await;
    let refused = send(&hub, "laptop", "plan", b"copy").await;
    assert!(refused.is_err());
    assert_eq!(kept(&hub, "plan"), None);
}

#[tokio::test]
async fn a_package_goes_once_its_space_ends_on_its_machine() {
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root, "", &["laptop"]).await;
    report(&hub, "laptop", &["plan", "fix"]).await;
    send(&hub, "laptop", "plan", b"plan").await.unwrap();
    send(&hub, "laptop", "fix", b"fix").await.unwrap();
    report(&hub, "laptop", &["fix"]).await;
    assert_eq!(kept(&hub, "plan"), None);
    assert_eq!(kept(&hub, "fix").as_deref(), Some(&b"fix"[..]));
}

#[tokio::test]
async fn a_package_goes_once_its_space_moves_to_another_machine() {
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root, "", &["laptop", "desk"]).await;
    report(&hub, "laptop", &["plan"]).await;
    send(&hub, "laptop", "plan", b"plan").await.unwrap();
    let (desk, plan) = (
        MemberId::from("desk".to_owned()),
        SpaceId::from("plan".to_owned()),
    );
    let claimed = move |tx: &Write<'_>| {
        directory::claim_space(tx, &desk, &plan, crate::time::UnixTime::EPOCH)
    };
    hub.store.write(claimed).await.unwrap();
    report(&hub, "desk", &["plan"]).await;
    assert_eq!(kept(&hub, "plan"), None);
}

#[tokio::test]
async fn an_always_on_machine_keeps_packages_on_the_hub_only_while_at_risk_or_dark() {
    use shoal_protocol::hub::availability::{AvailabilitySetting, Description};

    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root, "", &["laptop", "desk", "server"]).await;
    report(&hub, "desk", &["desk", "paused"]).await;
    // A pause handed it over, and it may wait at the hub for room elsewhere.
    let handed = send_handed_over(&hub, ("desk", "paused"), b"paused");
    handed.await.unwrap();
    for (member, availability) in [
        ("laptop", AvailabilitySetting::Intermittent),
        ("desk", AvailabilitySetting::AlwaysOn),
        ("server", AvailabilitySetting::AlwaysOn),
    ] {
        if member != "desk" {
            report(&hub, member, &[member]).await;
        }
        send(&hub, member, member, member.as_bytes()).await.unwrap();
        let description = Description {
            battery: false,
            availability,
            takeover_after_minutes: Default::default(),
        };
        let member = MemberId::from(member.to_owned());
        hub.describe_member(&member, description).await.unwrap();
    }
    let server = MemberId::from("server".to_owned());
    hub.hear_going_dark(&server, Default::default())
        .await
        .unwrap();
    for member in ["laptop", "desk", "server"] {
        let member = MemberId::from(member.to_owned());
        hub.forget_packages_out_of_risk(&member).await;
    }
    assert_eq!(kept(&hub, "laptop").as_deref(), Some(&b"laptop"[..]));
    assert_eq!(kept(&hub, "desk"), None);
    assert_eq!(kept(&hub, "paused").as_deref(), Some(&b"paused"[..]));
    assert_eq!(kept(&hub, "server").as_deref(), Some(&b"server"[..]));
}

#[tokio::test]
async fn revoking_a_machine_deletes_its_packages() {
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root, "", &["laptop"]).await;
    report(&hub, "laptop", &["plan"]).await;
    send(&hub, "laptop", "plan", b"plan").await.unwrap();
    hub.revoke_member("laptop", None).await.unwrap();
    assert_eq!(kept(&hub, "plan"), None);
}

#[tokio::test]
async fn a_hub_whose_disk_is_low_refuses_packages_and_alerts_once() {
    let root = tempfile::tempdir().unwrap();
    // No test machine's disk has a PiB free.
    let low = "[machine.overload.warning]\ndisk_free_gib = 1048576\n";
    let hub = hub(&root, low, &["laptop"]).await;
    report(&hub, "laptop", &["plan"]).await;
    for _ in 0..2 {
        assert!(send(&hub, "laptop", "plan", b"plan").await.is_err());
    }
    let alerts = hub.notifications.list(false, 50).await.unwrap();
    let refused = (alerts.iter())
        .filter(|alert| alert.kind == AlertKind::HubPackageRefused)
        .count();
    assert_eq!(refused, 1);
    assert_eq!(kept(&hub, "plan"), None);
}

#[tokio::test]
async fn a_package_goes_once_another_machine_takes_its_space_s_id_over() {
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root, "", &["laptop", "desk"]).await;
    report(&hub, "laptop", &["plan"]).await;
    send(&hub, "laptop", "plan", b"plan").await.unwrap();
    let (desk, plan) = (
        MemberId::from("desk".to_owned()),
        SpaceId::from("plan".to_owned()),
    );
    hub.record_space_claim(&desk, &plan, (None, false))
        .await
        .unwrap();
    // Its arrival there, as a move's, makes the space desk's.
    report(&hub, "desk", &["plan"]).await;
    assert_eq!(kept(&hub, "plan"), None);
}

#[tokio::test]
async fn a_machine_lacks_the_packages_of_its_own_spaces_the_hub_keeps_none_of() {
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root, "", &["laptop", "desk"]).await;
    report(&hub, "laptop", &["kept", "lacking"]).await;
    send(&hub, "laptop", "kept", b"kept").await.unwrap();
    // The desk took this one over, with a package of its own.
    report(&hub, "desk", &["taken"]).await;
    send(&hub, "desk", "taken", b"taken").await.unwrap();
    let laptop = MemberId::from("laptop".to_owned());
    let lacking = hub.packages_lacking_of(&laptop).await.unwrap();
    assert_eq!(lacking, [SpaceId::from("lacking".to_owned())]);
}

#[tokio::test]
async fn a_package_built_before_the_one_the_hub_keeps_leaves_it_whole() {
    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root, "", &["laptop"]).await;
    report(&hub, "laptop", &["plan"]).await;
    let (earlier, later) = (UnixTime::from_seconds(100), UnixTime::from_seconds(200));
    // The shutdown's final package arrives before a regular upload begun
    // earlier.
    let last = send_built(&hub, ("laptop", "plan"), b"final", later);
    last.await.unwrap();
    let stale = send_built(&hub, ("laptop", "plan"), b"older", earlier).await;
    assert!(stale.is_err());
    assert_eq!(kept(&hub, "plan").as_deref(), Some(&b"final"[..]));
}

#[tokio::test]
async fn a_regular_package_of_a_space_handed_over_stays_out_of_risk() {
    use shoal_protocol::hub::availability::{AvailabilitySetting, Description};

    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root, "", &["desk"]).await;
    report(&hub, "desk", &["paused"]).await;
    let handed = send_handed_over(&hub, ("desk", "paused"), b"handed");
    handed.await.unwrap();
    // The paused machine's regular look sends the space again.
    send(&hub, "desk", "paused", b"later").await.unwrap();
    let description = Description {
        battery: false,
        availability: AvailabilitySetting::AlwaysOn,
        takeover_after_minutes: Default::default(),
    };
    let desk = MemberId::from("desk".to_owned());
    hub.describe_member(&desk, description).await.unwrap();
    hub.forget_packages_out_of_risk(&desk).await;
    assert_eq!(kept(&hub, "paused").as_deref(), Some(&b"later"[..]));
}

#[test]
fn only_an_always_on_machine_that_is_not_dark_is_out_of_risk() {
    assert!(out_of_risk(Availability::AlwaysOn, None));
    assert!(!out_of_risk(
        Availability::AlwaysOn,
        Some(UnixTime::from_seconds(1))
    ));
    assert!(!out_of_risk(Availability::Intermittent, None));
}
