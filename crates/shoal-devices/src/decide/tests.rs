use proptest::prelude::*;
use shoal_protocol::devices::RenewalToken;

use super::*;
use crate::tokens::{self, TagKey};

fn at(seconds: i64) -> UnixTime {
    UnixTime::from_seconds(seconds)
}

fn quay() -> ClientId {
    "https://quay.example.com".parse().unwrap()
}

fn client() -> StoredClient {
    match approval(None, quay(), "HN05".into(), at(1)) {
        Approval::New(client) => client,
        Approval::Recorded(_) => panic!("nothing was recorded"),
    }
}

/// Fresh material numbered `n`, under the device key `key`.
fn fresh(n: u32, key: &TagKey) -> Fresh {
    Fresh {
        device: DeviceId::from("phone".to_owned()),
        access: format!("access-{n}").into(),
        nonce: format!("{n:02x}"),
        key: key.clone(),
    }
}

fn signed_in() -> Issued {
    let request = SignIn {
        client: quay(),
        account: "HN05".into(),
        name: "Quay on iPhone".parse().unwrap(),
    };
    sign_in(
        Some(&client()),
        request,
        &fresh(0, &tokens::key("key")),
        at(10),
    )
    .unwrap()
}

fn presented(token: &RenewalToken) -> Renewal {
    Renewal::read(token).unwrap()
}

#[test]
fn an_approval_records_a_new_client_only() {
    let approved = client();
    assert_eq!(approved.approved_by, "HN05");
    let again = approval(Some(&approved), quay(), "other".into(), at(2));
    assert_eq!(again, Approval::Recorded(approved));
}

#[test]
fn a_sign_in_needs_its_client_approved_first() {
    let request = SignIn {
        client: quay(),
        account: "HN05".into(),
        name: "Quay".parse().unwrap(),
    };
    let refused = sign_in(None, request, &fresh(0, &tokens::key("key")), at(1)).unwrap_err();
    assert_eq!(Reason::of(&refused), Some(Reason::NotFound));
}

#[test]
fn a_signed_in_device_acts_as_the_user_with_an_access_token_of_fifteen_minutes() {
    let issued = signed_in();
    assert_eq!(issued.device.grant, DeviceGrant::User);
    assert_eq!(issued.device.last_used, at(10));
    assert_eq!(issued.tokens.access_expires_at, at(10 + 15 * 60));
    assert_eq!(issued.access.hash, TokenHash::of("access-0"));
    let renewal = issued.tokens.renewal.expose();
    assert_eq!(issued.device.renewal.hash, TokenHash::of(renewal));
}

#[test]
fn an_access_token_vouches_for_its_device_until_it_expires() {
    let issued = signed_in();
    let (access, device) = (Some(&issued.access), Some(&issued.device));
    let device_vouched = vouched(access, device, at(10)).unwrap();
    assert_eq!(device_vouched.id, issued.device.id);
    assert_eq!(vouched(access, device, issued.access.expires_at), None);
    assert_eq!(vouched(None, device, at(10)), None);
    assert_eq!(vouched(access, None, at(10)), None);
}

#[test]
fn a_renewal_replaces_the_renewal_token_and_marks_the_device_used() {
    let issued = signed_in();
    let token = presented(&issued.tokens.renewal);
    let Renewed::Issued(renewed) = renewal(
        Some(&issued.device),
        &token,
        &fresh(1, &tokens::key("key")),
        at(20),
    ) else {
        panic!("the current token renews");
    };
    assert_eq!(renewed.device.renewal.generation, 1);
    assert_eq!(renewed.device.last_used, at(20));
    assert_eq!(renewed.device.signed_in_at, at(10));
    assert_ne!(renewed.tokens.renewal, issued.tokens.renewal);
    assert_eq!(renewed.tokens.access_expires_at, at(20 + 15 * 60));
}

#[test]
fn a_renewal_token_shoal_did_not_issue_revokes_nothing() {
    let issued = signed_in();
    let forged = Renewal::issue(&issued.device.id, 0, "00", &tokens::key("other"));
    let fresh = fresh(1, &tokens::key("key"));
    let refused = renewal(Some(&issued.device), &forged, &fresh, at(20));
    assert!(matches!(refused, Renewed::Refused), "{refused:?}");
    let token = presented(&issued.tokens.renewal);
    let gone = renewal(None, &token, &fresh, at(20));
    assert!(matches!(gone, Renewed::Refused), "{gone:?}");
}

proptest! {
    #![proptest_config(shoal_core::test_support::properties::config())]

    /// Each renewal takes the latest token once: any token a renewal
    /// replaced, used again, revokes the device.
    #[test]
    fn a_replaced_renewal_token_used_again_revokes_its_device(
        renewals in 1u32..8,
        reused in any::<prop::sample::Index>(),
    ) {
        let key = tokens::key("key");
        let mut issued = signed_in();
        let mut tokens = vec![issued.tokens.renewal.clone()];
        for n in 1..=renewals {
            let token = presented(&issued.tokens.renewal);
            let Renewed::Issued(next) = renewal(Some(&issued.device), &token, &fresh(n, &key), at(10 + i64::from(n))) else {
                panic!("the current token renews");
            };
            issued = *next;
            tokens.push(issued.tokens.renewal.clone());
        }
        let replaced = &tokens[reused.index(tokens.len() - 1)];
        let again = renewal(Some(&issued.device), &presented(replaced), &fresh(99, &key), at(100));
        prop_assert!(matches!(&again, Renewed::Reused(id) if *id == issued.device.id), "{:?}", again);
        let latest = presented(tokens.last().unwrap());
        let renewed = renewal(Some(&issued.device), &latest, &fresh(99, &key), at(100));
        prop_assert!(matches!(renewed, Renewed::Issued(_)));
    }
}

#[test]
fn revoking_a_client_takes_its_devices_and_all_devices_takes_every_device() {
    let quay_client = client();
    let app = StoredClient {
        id: "com.example.quay".parse().unwrap(),
        ..client()
    };
    let phone = signed_in().device;
    let tablet = StoredDevice {
        id: DeviceId::from("tablet".to_owned()),
        client: app.id.clone(),
        ..phone.clone()
    };
    let (clients, devices) = (
        vec![quay_client.clone(), app],
        vec![phone.clone(), tablet.clone()],
    );

    let by_client = revoking(&clients, &devices, &Revocation::Client(quay())).unwrap();
    assert_eq!(by_client.client, Some(quay_client));
    assert_eq!(by_client.devices, std::slice::from_ref(&phone));
    let one = revoking(&clients, &devices, &Revocation::Device(tablet.id.clone())).unwrap();
    assert_eq!((one.client, one.devices), (None, vec![tablet.clone()]));
    let all = revoking(&clients, &devices, &Revocation::AllDevices).unwrap();
    assert_eq!(all.devices, [phone, tablet]);
    for unknown in [
        Revocation::Device(DeviceId::from("watch".to_owned())),
        Revocation::Client("https://other.example.com".parse().unwrap()),
    ] {
        let refused = revoking(&clients, &devices, &unknown).unwrap_err();
        assert_eq!(Reason::of(&refused), Some(Reason::NotFound), "{refused:#}");
    }
}

#[test]
fn a_device_that_does_not_renew_for_thirty_days_expires_with_its_tokens() {
    let issued = signed_in();
    let stale = issued.device.last_used + DEVICE_LIFETIME;
    let other = StoredAccess {
        hash: TokenHash::of("other"),
        device: DeviceId::from("tablet".to_owned()),
        expires_at: at(11),
    };
    let tablet = StoredDevice {
        id: other.device.clone(),
        last_used: stale,
        ..issued.device.clone()
    };
    let devices = [issued.device.clone(), tablet];
    let accesses = [issued.access.clone(), other.clone()];

    let early = expired(&devices, &accesses, at(11));
    assert_eq!(early.devices, Vec::<DeviceId>::new());
    assert_eq!(early.access_tokens, std::slice::from_ref(&other.hash));
    let late = expired(&devices, &accesses, stale);
    assert_eq!(late.devices, std::slice::from_ref(&issued.device.id));
    assert_eq!(late.access_tokens, [other.hash]);
}

#[test]
fn a_revocation_names_a_device_by_its_id_and_a_client_by_its_origin_or_app_id() {
    let device = signed_in().device;
    let clients = [shoal_protocol::devices::ClientDevices {
        client: client().client(),
        devices: vec![device.device()],
    }];
    let by_id = named(&clients, device.id.as_str());
    assert_eq!(by_id, Some(Revocation::Device(device.id.clone())));
    let by_origin = named(&clients, "HTTPS://Quay.Example.com");
    assert_eq!(by_origin, Some(Revocation::Client(quay())));
    for machine in [
        "desk",
        "m2",
        "https://other.example.com",
        "com.example.other",
    ] {
        assert_eq!(named(&clients, machine), None, "{machine}");
    }
}

#[test]
fn a_device_that_outlived_its_lifetime_expires_instead_of_renewing() {
    let issued = signed_in();
    let token = presented(&issued.tokens.renewal);
    let fresh = fresh(1, &tokens::key("key"));
    let deadline = issued.device.last_used + DEVICE_LIFETIME;
    let just_before = deadline - std::time::Duration::from_secs(1);
    let renewed = renewal(Some(&issued.device), &token, &fresh, just_before);
    assert!(matches!(renewed, Renewed::Issued(_)), "{renewed:?}");
    for late in [deadline, deadline + std::time::Duration::from_secs(1)] {
        let renewed = renewal(Some(&issued.device), &token, &fresh, late);
        assert!(
            matches!(&renewed, Renewed::Expired(id) if *id == issued.device.id),
            "{renewed:?}"
        );
    }
}
