use super::*;

pub(super) fn deliveries() -> Vec<Delivery> {
    let deliveries = serde_json::json!([
        {"id": 1, "scope": "repo", "name": "labelled", "at": 1_700_000_000,
            "request": {"headers": [["x-forgejo-event", "issues"]], "body": "{}"}},
        {"id": 2, "scope": "global", "name": "nightly", "at": 1_700_000_060,
            "request": {"query": [["ref", "main"]], "body": ""}},
    ]);
    serde_json::from_value(deliveries).unwrap()
}

#[test]
fn a_delivery_is_kept_until_forgotten_and_listed_as_it_arrived() -> anyhow::Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let tx = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED)?;
    let at = UnixTime::from_seconds(5);
    let request = |body: &str| WebhookRequest {
        body: body.to_owned(),
        ..WebhookRequest::default()
    };
    let first = keep(tx, ("repo", "labelled"), at, request("first"));
    let second = keep(tx, ("other", "labelled"), at, request("second"));
    let bodies = |state: &State| -> Vec<String> {
        (all(state).into_iter())
            .map(|delivery| delivery.request.body)
            .collect()
    };
    assert_eq!(bodies(&tx.state()), ["first", "second"]);
    assert_eq!(get(&tx.state(), first).unwrap().scope, "repo");

    forget(tx, first);
    assert_eq!(get(&tx.state(), first), None);
    forget_scope(tx, "other");
    assert_eq!(get(&tx.state(), second), None);
    assert!(all(&tx.state()).is_empty());
    Ok(())
}
