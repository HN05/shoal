use serde_json::{from_value, json, to_value};

use super::*;

/// Callers and services of other releases read these, so they never change.
#[test]
fn the_messages_every_release_shares_keep_their_form() {
    let version = "1.2.3".to_owned();
    let asked = Asked {
        version: version.clone(),
        ask: Ask::<()>::Status,
    };
    assert_eq!(
        to_value(asked).unwrap(),
        json!({"version": "1.2.3", "ask": "status"})
    );

    let operations = vec![
        OperationStatus {
            name: "a".to_owned(),
            unavailable: None,
        },
        OperationStatus {
            name: "b".to_owned(),
            unavailable: Some("no Btrfs".to_owned()),
        },
    ];
    let replied = Replied {
        version,
        answer: Answer::Status(Status { operations }),
    };
    assert_eq!(
        to_value(replied).unwrap(),
        json!({"version": "1.2.3", "answer": {"status": {"operations": [
            {"name": "a"},
            {"name": "b", "unavailable": "no Btrfs"},
        ]}}})
    );
    for (refusal, form) in [
        (Refusal::Denied, "denied"),
        (Refusal::Incompatible, "incompatible"),
        (Refusal::Misconfigured, "misconfigured"),
        (Refusal::Busy, "busy"),
    ] {
        let answer = Answer::Refused(refusal);
        assert_eq!(to_value(answer).unwrap(), json!({"refused": form}));
    }
}

#[test]
fn a_run_with_an_unknown_field_is_refused() {
    let run = json!({"id": "1", "operation": null, "uid": 0});
    assert!(from_value::<Perform<()>>(run).is_err());
}
