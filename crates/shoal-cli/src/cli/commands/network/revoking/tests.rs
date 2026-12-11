use shoal_protocol::devices::{Client, ClientId, Device, DeviceGrant};

use super::*;

fn quay() -> ClientId {
    "https://quay.example.com".parse().unwrap()
}

fn device(id: &str) -> Device {
    Device {
        id: id.to_owned().into(),
        client: quay(),
        account: "HN05".into(),
        grant: DeviceGrant::User,
        name: "Quay on iPhone".parse().unwrap(),
        signed_in_at: UnixTime::from_seconds(1),
        last_used: UnixTime::from_seconds(2),
    }
}

fn client() -> Client {
    Client {
        id: quay(),
        approved_by: "HN05".into(),
        approved_at: UnixTime::from_seconds(1),
    }
}

#[test]
fn a_revoked_client_says_its_next_sign_in_asks_again_and_lists_its_devices() {
    let revoked = RevokedDevices {
        client: Some(client()),
        devices: vec![device("d1")],
    };
    let message = devices_message(&revoked);
    assert_eq!(
        message,
        "Revoked client https://quay.example.com; its next sign-in asks for approval again\n  device Quay on iPhone (d1)"
    );
    let none = RevokedDevices {
        client: None,
        devices: Vec::new(),
    };
    assert_eq!(devices_message(&none), "No device to revoke");
}

#[test]
fn the_picker_offers_each_client_then_its_devices_by_what_selects_them() {
    let clients = [ClientDevices {
        client: client(),
        devices: vec![device("d1"), device("d2")],
    }];
    let picked: Vec<String> = (device_entries(&clients).into_iter())
        .map(|(id, _)| id)
        .collect();
    assert_eq!(picked, ["https://quay.example.com", "d1", "d2"]);
}
