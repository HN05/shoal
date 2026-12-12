use shoal_apps::Holder;
use shoal_protocol::{
    apps::store::{AppScope, Write},
    devices::{AccessToken, ConnectionKey, DevicePass, DeviceTokens, GatewayPass, Revocation},
    protocol::{self, AppMethod, Body, ErrorCode, Method, RemoteError, Request, Response},
};
use tokio::net::UnixStream;

use super::*;
use crate::daemon::test_daemon::{HANG, TestDaemon};

/// A request of `method` from the gateway, for the device whose access
/// token is `access` on a connection of its own, or its own without one.
fn from_gateway(
    daemon: &TestDaemon,
    method: impl Into<Method>,
    access: Option<&AccessToken>,
) -> Request {
    let connection = ConnectionKey::generate();
    relayed(daemon, method, access, &connection)
}

/// A request of `method` from the gateway, for the device whose access
/// token is `access` on its connection `connection`, or its own without a
/// token.
fn relayed(
    daemon: &TestDaemon,
    method: impl Into<Method>,
    access: Option<&AccessToken>,
    connection: &ConnectionKey,
) -> Request {
    Request {
        gateway: Some(GatewayPass {
            credential: daemon.manager.gateway.clone(),
            device: access.map(|access| DevicePass {
                access: access.clone(),
                connection: connection.clone(),
            }),
        }),
        ..Request::new(method)
    }
}

/// The stream that sent `request`.
async fn sent(daemon: &TestDaemon, request: &Request) -> UnixStream {
    let mut stream = UnixStream::connect(&daemon.manager.paths.socket)
        .await
        .unwrap();
    protocol::write(&mut stream, request).await.unwrap();
    stream
}

/// The first answer to `request`.
async fn answer(daemon: &TestDaemon, request: Request) -> Body {
    let mut stream = sent(daemon, &request).await;
    let read = protocol::read::<Response>(&mut stream);
    tokio::time::timeout(HANG, read)
        .await
        .unwrap()
        .unwrap()
        .body
}

/// A device of the approved client `https://quay.example.com`, signed in
/// through the gateway.
async fn signed_in(daemon: &TestDaemon, name: &str) -> DeviceTokens {
    let client: shoal_protocol::devices::ClientId = "https://quay.example.com".parse().unwrap();
    let approve = DeviceMethod::ApproveClient {
        client: client.clone(),
        account: "HN05".into(),
    };
    answer(daemon, from_gateway(daemon, approve, None))
        .await
        .into_result()
        .unwrap();
    let sign_in = DeviceMethod::SignInDevice {
        client,
        account: "HN05".into(),
        name: name.parse().unwrap(),
    };
    match answer(daemon, from_gateway(daemon, sign_in, None)).await {
        Body::DeviceTokens(tokens) => tokens,
        body => panic!("expected the device's tokens, got {body:?}"),
    }
}

fn quay_entries() -> AppMethod {
    AppMethod::ListAppEntries {
        app: "quay".parse().unwrap(),
        scope: AppScope::Device,
        prefix: Default::default(),
    }
}

/// Write `key` among the own entries of `holder`.
async fn write_own(daemon: &TestDaemon, holder: Holder, key: &str) {
    let write = AppMethod::WriteAppEntry {
        app: "quay".parse().unwrap(),
        scope: AppScope::Device,
        write: Write {
            key: key.parse().unwrap(),
            content_type: "application/json".parse().unwrap(),
            replaces: None,
        },
        size: 2,
    };
    let apps = &daemon.manager.apps;
    apps.answer_kept(holder, write, Some(b"{}".to_vec()))
        .await
        .unwrap();
}

/// The keys of the own entries the device with `access` lists.
async fn listed_keys(daemon: &TestDaemon, access: &AccessToken) -> Vec<String> {
    match answer(daemon, from_gateway(daemon, quay_entries(), Some(access))).await {
        Body::AppEntries(entries) => (entries.into_iter())
            .map(|entry| entry.key.to_string())
            .collect(),
        body => panic!("expected the device's entries, got {body:?}"),
    }
}

fn code(body: Body) -> Option<ErrorCode> {
    let error = body.into_result().err()?;
    error
        .downcast_ref::<RemoteError>()
        .map(|remote| remote.code.clone())
}

#[tokio::test]
async fn two_devices_behind_one_gateway_keep_their_own_app_entries() {
    let daemon = TestDaemon::start().await;
    let phone = signed_in(&daemon, "Quay on iPhone").await;
    let tablet = signed_in(&daemon, "Quay on iPad").await;
    write_own(
        &daemon,
        Holder::Device(phone.device.clone()),
        "phone-layout",
    )
    .await;
    write_own(
        &daemon,
        Holder::Device(tablet.device.clone()),
        "tablet-layout",
    )
    .await;
    write_own(&daemon, Holder::Own, "machine-layout").await;

    assert_eq!(listed_keys(&daemon, &phone.access).await, ["phone-layout"]);
    assert_eq!(
        listed_keys(&daemon, &tablet.access).await,
        ["tablet-layout"]
    );
}

#[tokio::test]
async fn only_the_gateway_signs_devices_in_with_the_daemon_s_credential() {
    let daemon = TestDaemon::start().await;
    let sign_in = DeviceMethod::SignInDevice {
        client: "https://quay.example.com".parse().unwrap(),
        account: "HN05".into(),
        name: "Quay".parse().unwrap(),
    };
    let unscoped = answer(&daemon, Request::new(sign_in.clone())).await;
    assert_eq!(code(unscoped), Some(ErrorCode::NotReady));
    let mut forged = from_gateway(&daemon, sign_in, None);
    forged.gateway.as_mut().unwrap().credential = "forged".to_owned().into();
    assert_eq!(
        code(answer(&daemon, forged).await),
        Some(ErrorCode::NotReady)
    );
    let unknown = AccessToken::from("unknown".to_owned());
    let refused = answer(
        &daemon,
        from_gateway(&daemon, quay_entries(), Some(&unknown)),
    )
    .await;
    assert_eq!(code(refused), Some(ErrorCode::SignedOut));
}

#[tokio::test]
async fn revoking_a_device_closes_its_open_connection_and_refuses_its_token() {
    let daemon = TestDaemon::start().await;
    let phone = signed_in(&daemon, "Quay on iPhone").await;
    let holder = Holder::Device(phone.device.clone());
    write_own(&daemon, holder.clone(), "layout").await;
    let watch = from_gateway(&daemon, watch_entries(), Some(&phone.access));
    let mut watching = sent(&daemon, &watch).await;
    let first = protocol::read::<Response>(&mut watching);
    tokio::time::timeout(HANG, first).await.unwrap().unwrap();

    let revoke = DeviceMethod::RevokeDevices {
        revocation: Revocation::Device(phone.device.clone()),
    };
    answer(&daemon, Request::new(revoke))
        .await
        .into_result()
        .unwrap();

    let closed = async { while protocol::read::<Response>(&mut watching).await.is_ok() {} };
    tokio::time::timeout(HANG, closed).await.unwrap();
    let refused = answer(
        &daemon,
        from_gateway(&daemon, quay_entries(), Some(&phone.access)),
    )
    .await;
    assert_eq!(code(refused), Some(ErrorCode::SignedOut));
    let apps = &daemon.manager.apps;
    let own = apps.list_entries(holder, "quay".parse().unwrap(), Default::default());
    assert!(
        own.await.unwrap().is_empty(),
        "its own entries went with it"
    );
}

#[tokio::test]
async fn a_device_that_signs_out_hears_it_and_its_token_is_refused() {
    let daemon = TestDaemon::start().await;
    let phone = signed_in(&daemon, "Quay on iPhone").await;

    let sign_out = from_gateway(&daemon, DeviceMethod::SignOutDevice, Some(&phone.access));
    let Body::DevicesRevoked(revoked) = answer(&daemon, sign_out).await else {
        panic!("expected the device's own revocation");
    };

    let ids: Vec<_> = (revoked.devices.iter()).map(|device| &device.id).collect();
    assert_eq!(ids, [&phone.device]);
    let refused = answer(
        &daemon,
        from_gateway(&daemon, quay_entries(), Some(&phone.access)),
    )
    .await;
    assert_eq!(code(refused), Some(ErrorCode::SignedOut));
}

#[tokio::test]
async fn the_sweep_removes_the_own_entries_of_a_device_the_records_lack() {
    let daemon = TestDaemon::start().await;
    let phone = signed_in(&daemon, "Quay on iPhone").await;
    let stranded = shoal_ids::device_ids::DeviceId::generate();
    write_own(&daemon, Holder::Device(stranded.clone()), "layout").await;
    write_own(&daemon, Holder::Device(phone.device.clone()), "layout").await;

    let manager = &daemon.manager;
    manager.devices.expire(&**manager).await.unwrap();

    let apps = &manager.apps;
    let quay = || "quay".parse().unwrap();
    let stranded = apps.list_entries(Holder::Device(stranded), quay(), Default::default());
    assert!(stranded.await.unwrap().is_empty());
    assert_eq!(listed_keys(&daemon, &phone.access).await, ["layout"]);
}

fn watch_entries() -> AppMethod {
    AppMethod::WatchAppEntries {
        app: "quay".parse().unwrap(),
        scope: AppScope::Device,
        prefix: Default::default(),
    }
}

/// The gateway's renewal of `connection` with `access`.
async fn renew(daemon: &TestDaemon, connection: &ConnectionKey, access: &AccessToken) -> Body {
    let renew = DeviceMethod::RenewConnection {
        connection: connection.clone(),
        access: access.clone(),
    };
    answer(daemon, from_gateway(daemon, renew, None)).await
}

#[tokio::test]
async fn only_the_device_of_an_open_connection_renews_it() {
    let daemon = TestDaemon::start().await;
    let phone = signed_in(&daemon, "Quay on iPhone").await;
    let tablet = signed_in(&daemon, "Quay on iPad").await;
    let connection = ConnectionKey::generate();
    let watch = relayed(&daemon, watch_entries(), Some(&phone.access), &connection);
    let mut watching = sent(&daemon, &watch).await;
    let first = protocol::read::<Response>(&mut watching);
    tokio::time::timeout(HANG, first).await.unwrap().unwrap();

    let renewed = renew(&daemon, &connection, &phone.access).await;
    assert!(renewed.into_result().is_ok());
    let other = renew(&daemon, &connection, &tablet.access).await;
    assert_eq!(code(other), Some(ErrorCode::NotFound));
    let again = relayed(&daemon, quay_entries(), Some(&phone.access), &connection);
    assert_eq!(
        code(answer(&daemon, again).await),
        Some(ErrorCode::NotReady)
    );

    drop(watching);
    let closed = async {
        loop {
            let renewed = renew(&daemon, &connection, &phone.access).await;
            if code(renewed) == Some(ErrorCode::NotFound) {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(HANG, closed).await.unwrap();
}

/// A handler that stalls until `release`, then records that it finished.
async fn stalled(
    release: tokio::sync::oneshot::Receiver<()>,
    finished: &std::sync::atomic::AtomicBool,
) -> Option<()> {
    let _ = release.await;
    finished.store(true, std::sync::atomic::Ordering::SeqCst);
    Some(())
}

#[tokio::test]
async fn a_device_that_goes_mid_request_closes_its_connection_while_a_change_finishes() {
    let (daemon_end, mut client) = UnixStream::pair().unwrap();
    let closer = Closer::of(&daemon_end).unwrap();
    let (release, released) = tokio::sync::oneshot::channel();
    let finished = std::sync::atomic::AtomicBool::new(false);
    let client_side = async {
        let mut rest = Vec::new();
        tokio::io::AsyncReadExt::read_to_end(&mut client, &mut rest)
            .await
            .unwrap();
        release.send(()).unwrap();
    };

    let answering = unless_gone(async {}, &closer, false, stalled(released, &finished));
    let (answered, ()) = tokio::time::timeout(HANG, async { tokio::join!(answering, client_side) })
        .await
        .expect("the client saw its connection close before the change finished");

    assert_eq!(answered, None);
    assert!(finished.load(std::sync::atomic::Ordering::SeqCst));
}

#[tokio::test]
async fn a_device_that_goes_mid_request_cancels_a_read() {
    let (daemon_end, _client) = UnixStream::pair().unwrap();
    let closer = Closer::of(&daemon_end).unwrap();
    let (_release, released) = tokio::sync::oneshot::channel();
    let finished = std::sync::atomic::AtomicBool::new(false);

    let answering = unless_gone(async {}, &closer, true, stalled(released, &finished));
    let answered = tokio::time::timeout(HANG, answering)
        .await
        .expect("the read was cancelled");

    assert_eq!(answered, None);
    assert!(!finished.load(std::sync::atomic::Ordering::SeqCst));
}

#[tokio::test]
async fn an_answer_that_changes_state_finishes_when_its_device_goes() {
    let daemon = TestDaemon::start().await;
    let phone = signed_in(&daemon, "Quay on iPhone").await;
    let pass = GatewayPass {
        credential: daemon.manager.gateway.clone(),
        device: Some(DevicePass {
            access: phone.access.clone(),
            connection: ConnectionKey::generate(),
        }),
    };
    let Ok(Sender::Device(mut device)) = sender(&daemon.manager, None, Some(&pass)).await else {
        panic!("the gateway's pass names the device");
    };
    let (daemon_end, mut client) = UnixStream::pair().unwrap();
    let present = presence(Some(&mut *device), &daemon_end).unwrap();
    let (release, released) = tokio::sync::oneshot::channel();
    let finished = std::sync::atomic::AtomicBool::new(false);
    let answering = async {
        stalled(released, &finished).await;
        anyhow::Ok(())
    };
    let revoke = DeviceMethod::RevokeDevices {
        revocation: Revocation::Device(phone.device.clone()),
    };
    let client_side = async {
        answer(&daemon, Request::new(revoke))
            .await
            .into_result()
            .unwrap();
        let mut rest = Vec::new();
        tokio::io::AsyncReadExt::read_to_end(&mut client, &mut rest)
            .await
            .unwrap();
        release.send(()).unwrap();
    };

    let written = until_closed(&daemon.manager, present, false, answering);
    let (written, ()) = tokio::time::timeout(HANG, async { tokio::join!(written, client_side) })
        .await
        .expect("the client saw its connection close before the answer finished");

    written.unwrap();
    assert!(finished.load(std::sync::atomic::Ordering::SeqCst));
}
