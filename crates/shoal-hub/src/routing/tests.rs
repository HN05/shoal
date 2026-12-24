use super::*;
use crate::{
    identity::{Identity, KeyPair},
    members,
    stand_in::{self, StandIn},
    test_support::answering,
};

async fn join_laptop(hub: &Hub) -> MemberId {
    let key = Identity::new(&KeyPair::generate().unwrap()).unwrap().public;
    (hub.store)
        .write(move |tx| members::join(tx, "laptop", &key))
        .await
        .unwrap()
}

fn request() -> Forwarded {
    Forwarded {
        caller: Vouched::User,
        method: serde_json::json!({"send": {}}),
        summary: "send".into(),
        space: None,
        unheard: false,
    }
}

#[tokio::test]
async fn a_revoked_member_gets_no_request_even_with_an_open_link() {
    let root = tempfile::tempdir().unwrap();
    let hub = stand_in::hub(&root, Default::default()).await;
    let daemon = StandIn::default();
    let from = hub.own_machine(&daemon).await.unwrap();
    let laptop = join_laptop(&hub).await;
    let link = answering(|_| Reply::Delivered);
    let registration = hub.links.register(&laptop, "laptop").unwrap();
    registration.serve_calls(link.opener.clone());
    let route = || hub.route_request(&daemon, &from, &laptop, request(), Delivery::Now);
    assert!(matches!(route().await.unwrap(), Reply::Delivered));

    hub.revoke_member(laptop.as_str(), Some(&laptop))
        .await
        .unwrap();

    assert!(hub.links.calls(&laptop).is_some());
    let error = route().await.unwrap_err().to_string();
    assert!(error.contains("no machine"), "{error}");
}

#[tokio::test]
async fn a_request_right_after_a_reconnect_reaches_the_machine_once_its_link_serves_calls() {
    let root = tempfile::tempdir().unwrap();
    let hub = stand_in::hub(&root, Default::default()).await;
    let daemon = StandIn::default();
    let from = hub.own_machine(&daemon).await.unwrap();
    let laptop = join_laptop(&hub).await;
    let route = || hub.route_request(&daemon, &from, &laptop, request(), Delivery::Now);
    let refused = route().await.unwrap_err().to_string();
    assert!(refused.contains("offline"), "{refused}");
    let registration = hub.links.register(&laptop, "laptop").unwrap();
    let mut routed = Box::pin(route());
    let early = tokio::time::timeout(std::time::Duration::from_millis(50), &mut routed).await;
    assert!(early.is_err(), "{early:?}");

    let link = answering(|_| Reply::Delivered);
    registration.serve_calls(link.opener.clone());

    assert!(matches!(routed.await.unwrap(), Reply::Delivered));
}

#[tokio::test]
async fn a_machine_revoked_before_its_link_serves_calls_has_no_link_to_take_requests() {
    let root = tempfile::tempdir().unwrap();
    let hub = stand_in::hub(&root, Default::default()).await;
    let laptop = join_laptop(&hub).await;
    let registration = hub.links.register(&laptop, "laptop").unwrap();
    let mut waiting = Box::pin(hub.link_to(&laptop));
    assert!(futures_util::poll!(&mut waiting).is_pending());

    hub.revoke_member(laptop.as_str(), None).await.unwrap();
    let link = answering(|_| Reply::Delivered);
    registration.serve_calls(link.opener.clone());

    assert!(waiting.await.is_none());
}

#[test]
fn a_lost_reply_leaves_the_result_unknown_even_through_the_hub() {
    let cut = crate::session::Unanswered("link closed".into());
    let reply = crate::session::reply(Err(machine_error(cut.into())));
    let Reply::Failed { message } = reply else {
        panic!("{reply:?}");
    };
    assert!(message.contains("unknown"), "{message}");
    assert!(message.contains("link closed"), "{message}");

    let offline = Refusal::new(Reason::MachineUnreachable, "no hub link");
    let unsent = machine_error(offline.into()).to_string();
    assert!(unsent.contains("did not run"), "{unsent}");
}
