use shoal_ids::space_ids::SpaceId;
use shoal_protocol::config::permissions::{Permissions, PermissionsConfig};
use shoal_protocol::hub::link::{Call, Reply};
use shoal_protocol::hub::packages::HandoverId;
use shoal_protocol::hub::routing::{Forwarded, Vouched, VouchedSpace};
use shoal_protocol::priority::Priority;
use std::sync::Arc;

use super::{Answering, Calls, End, Side, open, serve, unreachable_if_cut};
use crate::refusal::Reason;
use crate::{frames::Message, streams::split};

#[tokio::test]
async fn a_call_fails_once_its_session_ends_without_waiting_for_its_timeout() {
    let (ours, theirs) = tokio::io::duplex(1 << 16);
    let (calls, served) = open(ours, Side::Member, "the hub");
    let answer = |_: Call, _: Answering| async { (Reply::Left, ()) };
    let (end, call) = tokio::join!(
        async {
            let pending = std::future::pending();
            let ended = serve(served, &calls, &Default::default(), answer, pending).await;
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
    let error = call.unwrap_err();
    let shown = error.to_string();
    assert!(shown.contains("closed"), "{shown}");
    // Cut off, the call refuses as an unreachable machine, which callers
    // wait out; so does one that can no longer be sent.
    let unreachable = Some(Reason::MachineUnreachable);
    assert_eq!(Reason::of(&unreachable_if_cut(error)), unreachable);
    let unsent = calls.call(Call::Members).await.unwrap_err();
    assert_eq!(Reason::of(&unreachable_if_cut(unsent)), unreachable);
}

#[test]
fn a_call_that_failed_otherwise_keeps_its_error() {
    let refused = anyhow::anyhow!("the hub has no permissions of space 7");
    assert_eq!(Reason::of(&unreachable_if_cut(refused)), None);
}

/// Both sides of a link over memory that carries `bytes` at a time, each
/// serving it: the member's calls, and the hub's, which answer
/// [`Call::Members`] with a reply of `reply` bytes and any other call with
/// [`Reply::Left`].
fn linked(bytes: usize, reply: usize) -> (Arc<Calls>, Arc<Calls>) {
    let (member, hub) = tokio::io::duplex(bytes);
    let side = |io, side, answer: fn(Call, usize) -> Reply| {
        let (calls, served) = open(io, side, "the other side");
        let serving = calls.clone();
        tokio::spawn(async move {
            let answer = |call, _: Answering| std::future::ready((answer(call, reply), ()));
            let pending = std::future::pending();
            serve(served, &serving, &Default::default(), answer, pending).await
        });
        calls
    };
    let member = side(member, Side::Member, |_, _| Reply::Left);
    let hub = side(hub, Side::Hub, |call, reply| match call {
        Call::Members => Reply::Unreachable {
            message: incompressible(reply),
        },
        _ => Reply::Left,
    });
    (member, hub)
}

/// `length` letters that compress to far more than a stream's first window.
fn incompressible(length: usize) -> String {
    (crate::compression::tests::noise(length).into_iter())
        .map(|byte| char::from(b'a' + byte % 26))
        .collect()
}

#[tokio::test]
async fn a_small_call_completes_while_a_large_message_s_reader_has_yet_to_read_it() {
    let reply = 8 << 20;
    let (member, _hub) = linked(16 << 10, reply);
    // The large reply's reader reads none of it until the small call is
    // answered, so the large reply cannot have crossed before.
    let stream = member.multiplexer.open().await.unwrap();
    let (mut reader, mut writer, link) = split(stream);
    let members = Message::of(&Call::Members).unwrap();
    writer.message(&members).await.unwrap();
    let small = member.call_within(Call::Leave, HANG).await.unwrap();
    assert!(matches!(small, Reply::Left), "{small:?}");
    let large = reader.message::<Reply>(|| link.dropped()).await.unwrap();
    assert!(
        matches!(&large, Reply::Unreachable { message } if message.len() == reply),
        "the large reply did not come whole"
    );
}

#[tokio::test]
async fn a_ping_is_answered_with_a_pong() {
    let (member, _hub) = linked(1 << 16, 0);
    let pong = member.call(Call::Ping).await.unwrap();
    assert!(matches!(pong, Reply::Pong), "{pong:?}");
}

/// How long a test waits for what must come, as a guard against a hang.
const HANG: std::time::Duration = std::time::Duration::from_secs(60);

/// A request that `caller` forwards, for the space `space` when given.
fn forwarded(caller: Vouched, space: Option<&str>) -> Call {
    forwarded_method(
        caller,
        space,
        serde_json::json!({"list_spaces": {"question": "control"}}),
    )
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
        reads_every_space: false,
        controls_every_space: false,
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
            handover: HandoverId(1),
        },
    ];

    for call in &calls {
        let (unit, _) = super::answer_unit(call);
        assert_eq!(unit.space, Some(space.clone()), "{}", call.name());
    }
}

#[test]
fn a_call_with_no_link_or_that_never_left_was_never_heard() {
    use super::{Unanswered, Unsent, never_heard};
    let unsent = anyhow::Error::new(Unsent("the link closed".into()));
    assert!(never_heard(&unsent));
    let unlinked = crate::refusal::Refusal::new(Reason::MachineUnreachable, "no link to the hub");
    assert!(never_heard(&unlinked.into()));
    let unanswered = anyhow::Error::new(Unanswered("no answer came".into()));
    assert!(!never_heard(&unanswered), "an unanswered call may have run");
    let refused = crate::refusal::Refusal::new(Reason::NotFound, "no such space");
    assert!(!never_heard(&refused.into()));
}
