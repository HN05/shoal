use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use shoal_hub::test_support::{Linked, join_stand_in};
use shoal_protocol::{
    hub::{
        link::{Call, Reply},
        routing::Answered,
    },
    item_numbers::ItemNumber,
    protocol::{ErrorCode, Request, SpaceMethod},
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
    let known = sent_by(manager, Some(&token), None).await.unwrap();
    assert_eq!(known.map(|caller| caller.space_id), Some(workspace.id));
    let unknown = ScopeToken::generate();
    assert!(
        sent_by(manager, Some(&unknown), None)
            .await
            .unwrap()
            .is_none()
    );
    // The user's request carries no token and goes as the user's.
    let user = sent_by(manager, None, None).await.unwrap();
    assert!(user.is_some_and(|caller| caller.space_id.is_root()));
    // A device's request goes as the device the gateway vouched for.
    let phone = VouchedDevice {
        id: "phone".to_owned().into(),
        grant: shoal_protocol::devices::DeviceGrant::User,
    };
    let device = sent_by(manager, None, Some(&phone)).await.unwrap();
    assert_eq!(device.and_then(|caller| caller.device), Some(phone));
}

/// How many calls of each kind a stand-in for the hub answered.
#[derive(Default)]
struct Asked {
    directory: AtomicUsize,
    route: AtomicUsize,
}

/// Join the daemon as the machine `laptop` to a stand-in for the hub, which
/// routes each request for a space with `routed` and counts the calls.
async fn join_routing(daemon: &TestDaemon, routed: Reply) -> (Linked, Arc<Asked>) {
    let asked = Arc::new(Asked::default());
    let counted = asked.clone();
    let answer = move |call| match call {
        Call::Directory => {
            counted.directory.fetch_add(1, Ordering::SeqCst);
            Reply::Directory(Default::default())
        }
        Call::Route { .. } => {
            counted.route.fetch_add(1, Ordering::SeqCst);
            routed.clone()
        }
        _ => Reply::Left,
    };
    let link = join_stand_in(&daemon.manager.hub, "laptop", answer).await;
    (link, asked)
}

/// The answer the daemon gives the status of space 90.
async fn status_of_away(daemon: &TestDaemon) -> Body {
    let mut stream = daemon.raw().await;
    let status = SpaceMethod::SpaceStatus {
        space: SpaceSelector::Number(90.into()),
    };
    let request = Request::new(Operation::Space(status));
    protocol::write(&mut stream, &request).await.unwrap();
    let response: Response = protocol::read(&mut stream).await.unwrap();
    response.body
}

#[tokio::test]
async fn a_request_for_another_machine_s_space_goes_to_the_hub_in_one_call() {
    let daemon = TestDaemon::start().await;
    let frames = vec![serde_json::to_value(Response::new(1, Body::Ok)).unwrap()];
    let (_link, asked) = join_routing(&daemon, Reply::Answered(Answered { frames })).await;
    let body = status_of_away(&daemon).await;
    assert!(matches!(body, Body::Ok), "{body:?}");
    assert_eq!(asked.route.load(Ordering::SeqCst), 1);
    assert_eq!(asked.directory.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_space_no_machine_has_is_refused_here_after_one_call() {
    let daemon = TestDaemon::start().await;
    let (_link, asked) = join_routing(&daemon, Reply::NoSpace).await;
    let body = status_of_away(&daemon).await;
    let Body::Error { code, message } = body else {
        panic!("a space no machine has is answered: {body:?}");
    };
    assert_eq!(
        (code, message.as_str()),
        (ErrorCode::NotFound, "no space s90")
    );
    assert_eq!(asked.route.load(Ordering::SeqCst), 1);
}
