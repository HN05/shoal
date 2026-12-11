use std::time::Duration;

use shoal_protocol::devices::{DeviceGrant, VouchedDevice};

use super::*;

const MINUTES_15: Duration = Duration::from_secs(15 * 60);

fn checked(device: &str, lasts: Duration) -> CheckedAccess {
    CheckedAccess {
        device: VouchedDevice {
            id: DeviceId::from(device.to_owned()),
            grant: DeviceGrant::User,
        },
        expires_at: UnixTime::now() + lasts,
    }
}

/// Whether `open` expires within `within` of the paused clock.
async fn expires_within(open: &mut OpenConnection, within: Duration) -> bool {
    tokio::time::timeout(within, open.expired()).await.is_ok()
}

#[tokio::test(start_paused = true)]
async fn a_connection_expires_with_its_token_unless_renewed() {
    let connections = Connections::default();
    let key = ConnectionKey::generate();
    let mut open = connections
        .open(key.clone(), &checked("phone", MINUTES_15))
        .unwrap();
    assert!(!expires_within(&mut open, MINUTES_15 / 2).await);

    connections
        .renew(&key, &checked("phone", MINUTES_15))
        .unwrap();

    assert!(!expires_within(&mut open, MINUTES_15 * 3 / 4).await);
    assert!(expires_within(&mut open, MINUTES_15 / 2).await);
}

#[test]
fn only_the_device_that_opened_a_connection_renews_it() {
    let connections = Connections::default();
    let key = ConnectionKey::generate();
    let _open = connections
        .open(key.clone(), &checked("phone", MINUTES_15))
        .unwrap();

    assert!(
        connections
            .renew(&key, &checked("tablet", MINUTES_15))
            .is_err()
    );
    let unknown = ConnectionKey::generate();
    assert!(
        connections
            .renew(&unknown, &checked("phone", MINUTES_15))
            .is_err()
    );
    assert!(
        connections
            .open(key, &checked("phone", MINUTES_15))
            .is_err()
    );
}

#[test]
fn a_closed_connection_is_no_longer_renewed() {
    let connections = Connections::default();
    let key = ConnectionKey::generate();
    let open = connections
        .open(key.clone(), &checked("phone", MINUTES_15))
        .unwrap();
    drop(open);

    assert!(
        connections
            .renew(&key, &checked("phone", MINUTES_15))
            .is_err()
    );
}
