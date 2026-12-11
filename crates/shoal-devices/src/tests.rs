use shoal_core::refusal::Reason;
use shoal_protocol::devices::{ClientId, DeviceTokens, Revocation};

use crate::stand_in::{Alone, Fixture};

fn quay() -> ClientId {
    "https://quay.example.com".parse().unwrap()
}

async fn signed_in(fixture: &Fixture, name: &str) -> DeviceTokens {
    let devices = &fixture.devices;
    devices.approve(quay(), "HN05".into()).await.unwrap();
    let name = name.parse().unwrap();
    devices.sign_in(quay(), "HN05".into(), name).await.unwrap()
}

#[tokio::test]
async fn two_devices_of_an_approved_client_are_two_callers() {
    let fixture = Fixture::new().await;
    let phone = signed_in(&fixture, "Quay on iPhone").await;
    let tablet = signed_in(&fixture, "Quay on iPad").await;
    let devices = &fixture.devices;

    assert_eq!(
        devices.vouched(&phone.access).unwrap().device.id,
        phone.device
    );
    assert_eq!(
        devices.vouched(&tablet.access).unwrap().device.id,
        tablet.device
    );
    assert_ne!(phone.device, tablet.device);
    let listed = devices.list();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].client.id, quay());
    assert_eq!(listed[0].devices.len(), 2);
    let approved_again = devices.approve(quay(), "other".into()).await.unwrap();
    assert_eq!(approved_again.approved_by, "HN05");
}

#[tokio::test]
async fn a_renewal_token_used_twice_revokes_its_device_at_once() {
    let fixture = Fixture::new().await;
    let phone = signed_in(&fixture, "Quay on iPhone").await;
    let devices = &fixture.devices;
    let renewed = devices.renew(&Alone, phone.renewal.clone()).await.unwrap();
    assert_eq!(renewed.device, phone.device);
    assert_ne!(renewed.renewal, phone.renewal);
    let mut revocations = devices.revocations();

    let reused = devices.renew(&Alone, phone.renewal).await.unwrap_err();

    assert_eq!(Reason::of(&reused), Some(Reason::SignedOut), "{reused:#}");
    revocations.of(&phone.device).await;
    assert!(fixture.forgotten.forgot(&phone.device));
    for access in [&phone.access, &renewed.access] {
        let refused = devices.vouched(access).unwrap_err();
        assert_eq!(Reason::of(&refused), Some(Reason::SignedOut));
    }
    let after = devices.renew(&Alone, renewed.renewal).await.unwrap_err();
    assert_eq!(Reason::of(&after), Some(Reason::SignedOut));
}

#[tokio::test]
async fn revoking_a_client_revokes_its_devices_and_asks_its_next_sign_in_again() {
    let fixture = Fixture::new().await;
    let phone = signed_in(&fixture, "Quay on iPhone").await;
    let devices = &fixture.devices;
    let mut revocations = devices.revocations();

    let revoked = devices
        .revoke(&Alone, Revocation::Client(quay()))
        .await
        .unwrap();

    assert_eq!(revoked.client.map(|client| client.id), Some(quay()));
    assert_eq!(revoked.devices.len(), 1);
    revocations.of(&phone.device).await;
    assert!(fixture.forgotten.forgot(&phone.device));
    assert!(devices.vouched(&phone.access).is_err());
    assert_eq!(devices.client(&quay()), None);
    let name = "Quay".parse().unwrap();
    let refused = devices
        .sign_in(quay(), "HN05".into(), name)
        .await
        .unwrap_err();
    assert_eq!(Reason::of(&refused), Some(Reason::NotFound));
}
