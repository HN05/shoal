use std::sync::Arc;

use shoal_ids::member_ids::MemberId;

use super::Links;
use crate::test_support::linked;

#[test]
fn another_installation_cannot_open_a_held_credential() {
    let (links, member) = (Links::default(), MemberId::generate());
    let _first = links.register(&member, "desk").unwrap();
    assert!(links.register(&member, "copy").is_none());
}

#[tokio::test]
async fn the_same_installation_replaces_its_lost_link() {
    let (links, member) = (Links::default(), MemberId::generate());
    let first = links.register(&member, "desk").unwrap();
    let second = links.register(&member, "desk").unwrap();
    first.stopped().await;
    drop(first);
    let connected = links.connected();
    assert!(connected.contains(&member), "{connected:?}");
    drop(second);
    assert!(links.connected().is_empty());
}

#[tokio::test]
async fn a_registered_link_is_waited_for_until_it_serves_calls() {
    let (links, member) = (Links::default(), MemberId::generate());
    let registration = links.register(&member, "desk").unwrap();
    let mut waiting = Box::pin(links.calls_once_serving(&member));
    assert!(futures_util::poll!(&mut waiting).is_pending());

    let link = linked();
    registration.serve_calls(link.opener.clone());

    let calls = waiting.await.unwrap();
    assert!(Arc::ptr_eq(&calls, &link.opener));
}

#[tokio::test]
async fn a_wait_ends_with_the_link_that_never_served() {
    let (links, member) = (Links::default(), MemberId::generate());
    let registration = links.register(&member, "desk").unwrap();
    let mut waiting = Box::pin(links.calls_once_serving(&member));
    assert!(futures_util::poll!(&mut waiting).is_pending());

    drop(registration);

    assert!(waiting.await.is_none());
}

#[tokio::test]
async fn a_wait_goes_on_with_the_link_that_replaces_the_awaited_one() {
    let (links, member) = (Links::default(), MemberId::generate());
    let replaced = links.register(&member, "desk").unwrap();
    let mut waiting = Box::pin(links.calls_once_serving(&member));
    assert!(futures_util::poll!(&mut waiting).is_pending());

    let registration = links.register(&member, "desk").unwrap();
    drop(replaced);
    assert!(futures_util::poll!(&mut waiting).is_pending());
    let link = linked();
    registration.serve_calls(link.opener.clone());

    let calls = waiting.await.unwrap();
    assert!(Arc::ptr_eq(&calls, &link.opener));
}
