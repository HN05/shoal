use serde_json::json;

use super::*;

#[test]
fn classifies_requests_and_notifications_by_their_id() {
    let request = json!({"jsonrpc": "2.0", "id": 7, "method": "m", "params": {"a": 1}});
    let notification =
        json!({"jsonrpc": "2.0", "method": "$/cancelRequest", "params": {"id": "x"}});

    assert_eq!(
        Incoming::classify(request),
        Incoming::Request {
            id: Id::Number(7),
            method: "m".into(),
            params: Params::Named(json!({"a": 1}).as_object().unwrap().clone()),
        }
    );
    assert!(matches!(
        Incoming::classify(notification),
        Incoming::Notification { method, .. } if method == "$/cancelRequest"
    ));
}

#[test]
fn takes_missing_params_as_none_named() {
    let request = json!({"jsonrpc": "2.0", "id": "a", "method": "m"});

    assert!(matches!(
        Incoming::classify(request),
        Incoming::Request { params: Params::Named(params), .. } if params.is_empty()
    ));
}

#[test]
fn marks_positional_params() {
    let request = json!({"jsonrpc": "2.0", "id": 1, "method": "m", "params": ["s12/t3"]});

    assert!(matches!(
        Incoming::classify(request),
        Incoming::Request {
            params: Params::Other,
            ..
        }
    ));
}

#[test]
fn refuses_invalid_messages_keeping_a_valid_id() {
    let cases = [
        (json!([{"jsonrpc": "2.0", "id": 1, "method": "m"}]), None),
        (json!({"id": 1, "method": "m"}), Some(Id::Number(1))),
        (json!({"jsonrpc": "2.0", "id": null, "method": "m"}), None),
        (json!({"jsonrpc": "2.0", "id": 1.5, "method": "m"}), None),
        (
            json!({"jsonrpc": "2.0", "id": "b", "method": 3}),
            Some(Id::String("b".into())),
        ),
        (json!({"jsonrpc": "2.0", "id": 2}), Some(Id::Number(2))),
    ];
    for (message, expected) in cases {
        let classified = Incoming::classify(message.clone());

        assert!(
            matches!(&classified, Incoming::Invalid { id, .. } if *id == expected),
            "{message}: {classified:?}"
        );
    }
}

#[test]
fn ignores_responses() {
    let response = json!({"jsonrpc": "2.0", "id": 1, "result": null});

    assert_eq!(Incoming::classify(response), Incoming::Response);
}

#[test]
fn serializes_responses_and_notifications() {
    let result = Outgoing::response(Some(Id::String("a".into())), Outcome::Result(json!([])));
    let error = Outgoing::error(None, ErrorObject::new(codes::PARSE_ERROR, "bad"));
    let notification = Outgoing::notification("n", json!({}));

    assert_eq!(
        serde_json::to_value(result).unwrap(),
        json!({"jsonrpc": "2.0", "id": "a", "result": []})
    );
    assert_eq!(
        serde_json::to_value(error).unwrap(),
        json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": "bad"}})
    );
    assert_eq!(
        serde_json::to_value(notification).unwrap(),
        json!({"jsonrpc": "2.0", "method": "n", "params": {}})
    );
}
