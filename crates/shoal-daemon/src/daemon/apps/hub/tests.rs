use std::sync::Arc;

use shoal_protocol::{
    apps::store::{AppScope, Write},
    protocol::{AppMethod, Body, ErrorCode, RemoteError, Response},
};

use crate::daemon::{Manager, test_support};
use shoal_hub::test_support::linked;

/// The frames the hub answers a member's `method` with, a write of `bytes`.
async fn answered(
    manager: &Arc<Manager>,
    method: AppMethod,
    bytes: Option<&[u8]>,
) -> Vec<Response> {
    let link = linked();
    let (mut incoming, out) = link.stream();
    let data = bytes.map(<[u8]>::to_vec);
    manager.serve_app_request(method, data, out).unwrap();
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
async fn the_hub_keeps_the_shared_entries_and_no_machine_s_own() {
    let (_root, manager) = test_support::manager().await;
    let first = answered(&manager, write(AppScope::Shared), Some(b"{}")).await;
    let first = first.into_iter().next().unwrap().body.into_result();
    assert!(matches!(first, Ok(Body::Ok)), "{first:?}");
    let link = linked();
    let (_, out) = link.stream();
    let own = manager.serve_app_request(write(AppScope::Device), Some(b"{}".to_vec()), out);
    assert!(own.is_err());
}

#[tokio::test]
async fn a_write_without_its_bytes_is_only_checked() {
    let (_root, manager) = test_support::manager().await;
    let checked = answered(&manager, write(AppScope::Shared), None).await;
    let checked = checked.into_iter().next().unwrap().body.into_result();
    assert!(matches!(checked, Ok(Body::Ok)), "{checked:?}");
    answered(&manager, write(AppScope::Shared), Some(b"{}")).await;
    // The entry exists now, so a write that names no revision is refused
    // before its bytes come.
    let refused = answered(&manager, write(AppScope::Shared), None).await;
    let refused = refused.into_iter().next().unwrap().body.into_result();
    let refused = refused.unwrap_err();
    let code = (refused.downcast_ref::<RemoteError>()).map(|remote| remote.code.clone());
    assert_eq!(code, Some(ErrorCode::StaleRevision));
}
