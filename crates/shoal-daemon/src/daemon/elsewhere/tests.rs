use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use serde_json::json;
use shoal_hub::test_support::{Linked, join_stand_in};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    hub::{
        link::{Call, Reply},
        routing::Answered,
    },
    item_numbers::ItemNumber,
    protocol::{Request, SpaceMethod},
};

use super::*;
use crate::daemon::test_daemon::TestDaemon;

#[test]
fn a_space_s_process_acts_in_its_own_space_and_the_user_in_the_one_it_names() {
    let named = SpaceSelector::Number(4.into());
    let token = ScopeToken::generate();
    let acting = Target::Acting(&named);
    assert_eq!(target_space(acting, Some(&token)), None);
    assert_eq!(target_space(acting, None), Some(named));
}

#[test]
fn an_item_is_in_the_space_its_number_begins_with() {
    let number = ItemNumber {
        space: 5.into(),
        item: 2,
    };
    let space = target_space(Target::Item(&number), Some(&ScopeToken::generate()));
    assert_eq!(space, Some(SpaceSelector::Number(5.into())));
}

#[tokio::test]
async fn a_token_this_daemon_does_not_know_vouches_for_no_one() {
    let daemon = TestDaemon::start().await;
    let manager = &daemon.manager;
    let workspace = daemon.workspace("here").await;
    let token = daemon.scope_token(&workspace).await;
    let known = scoped_caller(manager, Some(&token)).await.unwrap();
    assert_eq!(
        known.flatten().map(|caller| caller.space_id),
        Some(workspace.id)
    );
    let unknown = ScopeToken::generate();
    assert!(
        scoped_caller(manager, Some(&unknown))
            .await
            .unwrap()
            .is_none()
    );
    // The user's request carries no token and goes as the user's.
    assert!(matches!(
        scoped_caller(manager, None).await.unwrap(),
        Some(None)
    ));
}

/// Join the daemon as the machine `laptop` to a stand-in for the hub, which
/// lists the space `away`, number 90, below `parent` on the machine `desk`,
/// connected when `connected`, and answers what goes there with `Ok`.
/// Returns the link with how many times the hub's directory was asked for.
async fn join_with_away(
    daemon: &TestDaemon,
    parent: Option<&SpaceId>,
    connected: bool,
) -> (Linked, Arc<AtomicUsize>) {
    let directory = json!({
        "machines": [{
            "id": "desk", "kind": "machine", "name": "desk", "version": null,
            "joined_at": 1, "last_seen": null, "connected": connected, "hub": false,
        }],
        "spaces": [{
            "machine": "desk", "id": "away", "number": 90, "name": "away",
            "kind": "chat", "status": "working", "parent": parent, "reported_at": 0,
        }],
    });
    let directory = serde_json::from_value(directory).unwrap();
    let asked = Arc::new(AtomicUsize::new(0));
    let counted = asked.clone();
    let answer = move |call| match call {
        Call::Directory => {
            counted.fetch_add(1, Ordering::SeqCst);
            Reply::Directory(Clone::clone(&directory))
        }
        Call::Forward { .. } => Reply::Answered(Answered {
            frames: vec![serde_json::to_value(Response::new(1, Body::Ok)).unwrap()],
        }),
        _ => Reply::Left,
    };
    let link = join_stand_in(&daemon.manager.hub, "laptop", answer).await;
    (link, asked)
}

/// The answer the daemon gives the status of space 90 under `scope`.
async fn status_of_away(daemon: &TestDaemon, scope: Option<ScopeToken>) -> Body {
    let mut stream = daemon.raw().await;
    let status = SpaceMethod::SpaceStatus {
        space: SpaceSelector::Number(90.into()),
    };
    let request = Request {
        scope,
        ..Request::new(Operation::Space(status))
    };
    protocol::write(&mut stream, &request).await.unwrap();
    let response: Response = protocol::read(&mut stream).await.unwrap();
    response.body
}

#[tokio::test]
async fn a_request_forwarded_to_another_machine_asks_for_the_directory_once() {
    let daemon = TestDaemon::start().await;
    let (_link, asked) = join_with_away(&daemon, None, true).await;
    let body = status_of_away(&daemon, None).await;
    assert!(matches!(body, Body::Ok), "{body:?}");
    assert_eq!(asked.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_status_an_offline_machine_reported_asks_for_the_directory_once() {
    let daemon = TestDaemon::start().await;
    let workspace = daemon.workspace("here").await;
    let token = daemon.scope_token(&workspace).await;
    let (_link, asked) = join_with_away(&daemon, Some(&workspace.id), false).await;
    let body = status_of_away(&daemon, Some(token)).await;
    let Body::ReportedStatus(reported) = body else {
        panic!("the offline machine's report does not answer: {body:?}");
    };
    assert_eq!(reported.space.space.id, SpaceId::from("away"));
    assert_eq!(asked.load(Ordering::SeqCst), 1);
}
