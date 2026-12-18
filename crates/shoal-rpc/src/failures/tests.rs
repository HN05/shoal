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
fn reports_a_refusal_of_an_unknown_code_as_operation_failed() {
    let refusal = RemoteError {
        code: ErrorCode::Unknown("rate_limited".into()),
        message: "too many requests".into(),
    };

    assert_eq!(code(anyhow::Error::new(refusal)), "operation_failed");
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
        code: SessionCode::NoSubscription,
        message: "no subscription 4".into(),
    };

    assert_eq!(code(refused.into()), "no_subscription");
}

#[test]
fn reports_other_failures_as_operation_failed() {
    assert_eq!(code(anyhow::anyhow!("disk full")), "operation_failed");
}

#[test]
fn the_schema_lists_every_code_a_failure_carries() {
    let mut generator = SchemaGenerator::default();
    let schema = failure_codes(&mut generator).to_value();
    let listed: Vec<&str> = (schema["enum"].as_array().unwrap().iter())
        .filter_map(serde_json::Value::as_str)
        .collect();
    let queued = Queued {
        machine: MemberId::generate(),
        name: "laptop".into(),
        last_seen: None,
        expires_at: UnixTime::from_seconds(10),
    };
    let carried = [
        code(anyhow::Error::new(queued)),
        code(anyhow::anyhow!("an unexpected failure")),
        SessionCode::NoSubscription.as_str().to_owned(),
        ErrorCode::NotFound.to_string(),
    ];

    let missing: Vec<&String> = carried
        .iter()
        .filter(|code| !listed.contains(&code.as_str()))
        .collect();

    assert_eq!(missing, Vec::<&String>::new(), "{listed:?}");
}
