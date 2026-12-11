use std::sync::Arc;

use shoal_ids::device_ids::DeviceId;
use shoal_protocol::{
    apps::store::{AppScope, Write},
    protocol::{AppMethod, Body, ErrorCode, RemoteError, Response},
};

use crate::daemon::{Manager, test_support};
use shoal_hub::test_support::linked;

/// The frames the hub answers a member's `method` with, for the device
/// `device` it vouches for, a write of `bytes`.
async fn answered(
    manager: &Arc<Manager>,
    (method, device): (AppMethod, Option<&DeviceId>),
    bytes: Option<&[u8]>,
) -> Vec<Response> {
    let link = linked();
    let (mut incoming, out) = link.stream();
    let data = bytes.map(<[u8]>::to_vec);
    manager
        .serve_app_request(method, device.cloned(), data, out)
        .unwrap();
    let mut all = shoal_protocol::protocol::FrameBuffer::default();
    while let Some(bytes) = incoming.next().await.unwrap() {
        all.extend(&bytes);
    }
    std::iter::from_fn(|| all.take_value().unwrap()).collect()
}

fn write(scope: AppScope) -> AppMethod {
    AppMethod::WriteAppEntry {
        app: "quay".parse().unwrap(),
        scope,
        write: Write {
            key: "layout".parse().unwrap(),
            content_type: "application/json".parse().unwrap(),
            replaces: None,
        },
        size: 2,
    }
}

#[tokio::test]
async fn each_device_s_own_entries_on_the_hub_are_its_own_and_shared_ones_everyone_s() {
    let (_root, manager) = test_support::manager().await;
    let (phone, tablet) = (DeviceId::generate(), DeviceId::generate());
    for scope in [AppScope::Device, AppScope::Shared] {
        let first = answered(&manager, (write(scope), Some(&phone)), Some(b"{}")).await;
        let first = first.into_iter().next().unwrap().body.into_result();
        assert!(first.is_ok(), "{first:?}");
        // The same new entry from the other device: its own is new, the
        // shared one is there already.
        let second = answered(&manager, (write(scope), Some(&tablet)), Some(b"[]")).await;
        let second = second.into_iter().next().unwrap().body.into_result();
        assert_eq!(second.is_err(), scope == AppScope::Shared, "{second:?}");
    }
}

#[tokio::test]
async fn the_hub_keeps_no_machine_s_own_entries() {
    let (_root, manager) = test_support::manager().await;
    let link = linked();
    let (_, out) = link.stream();
    let own = manager.serve_app_request(write(AppScope::Device), None, Some(b"{}".to_vec()), out);
    assert!(own.is_err());
}

#[tokio::test]
async fn a_write_without_its_bytes_is_only_checked() {
    let (_root, manager) = test_support::manager().await;
    let checked = answered(&manager, (write(AppScope::Shared), None), None).await;
    let checked = checked.into_iter().next().unwrap().body.into_result();
    assert!(matches!(checked, Ok(Body::Ok)), "{checked:?}");
    answered(&manager, (write(AppScope::Shared), None), Some(b"{}")).await;
    // The entry exists now, so a write that names no revision is refused
    // before its bytes come.
    let refused = answered(&manager, (write(AppScope::Shared), None), None).await;
    let refused = refused.into_iter().next().unwrap().body.into_result();
    let refused = refused.unwrap_err();
    let code = (refused.downcast_ref::<RemoteError>()).map(|remote| remote.code.clone());
    assert_eq!(code, Some(ErrorCode::StaleRevision));
}
