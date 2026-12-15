use super::*;
use crate::{
    identity::{Identity, KeyPair},
    members,
    stand_in::{self, StandIn},
    test_support::answering,
};

#[tokio::test]
async fn a_revoked_member_gets_no_request_even_with_an_open_link() {
    let root = tempfile::tempdir().unwrap();
    let hub = stand_in::hub(&root, Default::default()).await;
    let daemon = StandIn::default();
    let from = hub.own_machine(&daemon).await.unwrap();
    let key = Identity::new(&KeyPair::generate().unwrap()).unwrap().public;
    let laptop = hub
        .store
        .write(move |tx| members::join(tx, "laptop", &key))
        .await
        .unwrap();
    let link = answering(|_| Reply::Delivered);
    let registration = hub.links.register(&laptop, "laptop").unwrap();
    registration.serve_calls(link.opener.clone());
    let route = || {
        let request = Forwarded {
            caller: Vouched::User,
            method: serde_json::json!({"send": {}}),
            summary: "send".into(),
            space: None,
            unheard: false,
        };
        hub.route_request(&daemon, &from, &laptop, request, Delivery::Now)
    };
    assert!(matches!(route().await.unwrap(), Reply::Delivered));

    hub.revoke_member(laptop.as_str(), Some(&laptop))
        .await
        .unwrap();

    assert!(hub.links.calls(&laptop).is_some());
    let error = route().await.unwrap_err().to_string();
    assert!(error.contains("no machine"), "{error}");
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
