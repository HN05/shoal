use shoal_ids::space_ids::SpaceId;
use shoal_protocol::config::permissions::{Permissions, PermissionsConfig};
use shoal_protocol::hub::link::{Call, Reply};
use shoal_protocol::hub::routing::{Forwarded, Vouched, VouchedSpace};
use shoal_schedule::priority::Priority;
use tokio::io::BufReader;

use super::{Calls, End, serve};
use crate::transport::Channel;

#[tokio::test(start_paused = true)]
async fn a_call_fails_once_its_session_ends_without_waiting_for_its_timeout() {
    let (ours, theirs) = tokio::io::duplex(1 << 16);
    let (read, write) = tokio::io::split(ours);
    let channel = Channel::stream(BufReader::new(read), write);
    let calls = Calls::new(channel.sender(), "the hub");
    let answer = |_: Call| async { (Reply::Left, ()) };
    let (end, call) = tokio::join!(
        async {
            let ended = serve(
                channel,
                &calls,
                &Default::default(),
                answer,
                std::future::pending(),
            )
            .await;
            assert!(matches!(ended, End::Closed));
        },
        async {
            let call = calls.call(Call::Members);
            tokio::pin!(call);
            // The call is out; the other side then hangs up unanswered.
            tokio::select! {
                biased;
                result = &mut call => return result,
                () = tokio::task::yield_now() => {}
            }
            drop(theirs);
            call.await
        },
    );
    let () = end;
    let error = call.unwrap_err().to_string();
    assert!(error.contains("closed"), "{error}");
    assert!(calls.call(Call::Members).await.is_err());
}

#[tokio::test(start_paused = true)]
async fn a_call_its_caller_gives_up_on_waits_for_no_reply() {
    let (ours, _theirs) = tokio::io::duplex(1 << 16);
    let (read, write) = tokio::io::split(ours);
    let channel = Channel::stream(BufReader::new(read), write);
    let calls = Calls::new(channel.sender(), "the hub");
    let waited = std::time::Duration::from_secs(3);
    let given_up = tokio::time::timeout(waited, calls.call(Call::Members)).await;
    assert!(given_up.is_err());
    let pending = calls.pending.lock().unwrap();
    assert_eq!(pending.as_ref().map(|pending| pending.len()), Some(0));
}

/// A request that `caller` forwards, for the space `space` when given.
fn forwarded(caller: Vouched, space: Option<&str>) -> Call {
    forwarded_method(caller, space, serde_json::json!("list_spaces"))
}

/// The request `method` that `caller` forwards, for the space `space` when
/// given.
fn forwarded_method(caller: Vouched, space: Option<&str>, method: serde_json::Value) -> Call {
    let request = Forwarded {
        caller,
        method,
        summary: "list".into(),
        space: space.map(SpaceId::from),
        unheard: false,
    };
    Call::Serve { request }
}

/// The process of the space `space`, as its machine vouches for it.
fn vouched(space: &str) -> Vouched {
    Vouched::Space(VouchedSpace {
        space: SpaceId::from(space),
        everywhere: false,
        permissions: Permissions::of_mode(PermissionsConfig::KEY_DEFAULTS),
        granted: None,
        read_only: false,
        priority: Priority::NORMAL,
        agent: None,
        chat_modes: Vec::new(),
    })
}

#[test]
fn an_answer_acts_for_the_space_its_forwarded_request_names() {
    let call = forwarded(vouched("caller"), Some("named"));

    let (unit, _) = super::answer_unit(&call);

    assert_eq!(unit.space, Some(SpaceId::from("named")));
}

#[test]
fn an_answer_to_a_request_that_names_no_space_acts_for_its_caller() {
    let (scoped, _) = super::answer_unit(&forwarded(vouched("caller"), None));
    let (user, _) = super::answer_unit(&forwarded(Vouched::User, None));

    assert_eq!(scoped.space, Some(SpaceId::from("caller")));
    assert_eq!(user.space, None);
}

#[test]
fn an_answer_to_the_users_request_acts_for_the_space_its_method_names() {
    let method = serde_json::json!({"progress": {"space": "named"}});
    let call = forwarded_method(Vouched::User, None, method);

    let (unit, _) = super::answer_unit(&call);

    assert_eq!(unit.space, Some(SpaceId::from("named")));
}

#[test]
fn an_answer_to_a_call_about_one_space_acts_for_it() {
    let space = SpaceId::from("moving");
    let calls = [
        Call::Kept {
            space: space.clone(),
        },
        Call::Release {
            space: space.clone(),
        },
    ];

    for call in &calls {
        let (unit, _) = super::answer_unit(call);
        assert_eq!(unit.space, Some(space.clone()), "{}", call.name());
    }
}
