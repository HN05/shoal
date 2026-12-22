use super::*;

#[test]
fn invalid_resource_policy_names_the_unknown_field() {
    let error = serde_json::from_str::<Configured>(r#"{"labels":["phone"],"capcity":2}"#)
        .unwrap_err()
        .to_string();
    assert!(error.contains("capcity"), "{error}");
}
