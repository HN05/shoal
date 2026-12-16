use shoal_ids::member_ids::MemberId;
use shoal_protocol::time::UnixTime;

use super::*;

fn code(error: anyhow::Error) -> String {
    Failure::of(&error).code
}

#[test]
fn reports_a_daemon_refusal_under_its_code() {
    let refusal = RemoteError {
        code: ErrorCode::ScopeDenied,
        message: "s3 is outside the scope".into(),
    };

    assert_eq!(
        code(anyhow::Error::new(refusal).context("open the thread")),
        "scope_denied"
    );
}

#[test]
fn reports_a_held_request_with_its_machine() {
    let queued = Queued {
        machine: MemberId::generate(),
        name: "laptop".into(),
        last_seen: None,
        expires_at: UnixTime::from_seconds(10),
    };

    let failure = Failure::of(&anyhow::Error::new(queued));

    assert_eq!(failure.code, "held");
    assert!(matches!(failure.details, Some(Details::Held { held }) if held.name == "laptop"));
}

#[test]
fn reports_a_session_refusal_under_its_code() {
    let refused = Refused {
        code: session::NO_SUBSCRIPTION,
        message: "no subscription 4".into(),
    };

    assert_eq!(code(refused.into()), "no_subscription");
}

#[test]
fn reports_other_failures_as_operation_failed() {
    assert_eq!(code(anyhow::anyhow!("disk full")), "operation_failed");
}
