use super::*;

#[test]
fn an_account_hash_never_holds_the_account() {
    let hash = AccountHash::of("dev@example.com");
    let text = serde_json::to_string(&hash).unwrap_or_default();
    assert!(!text.contains("example"), "{text}");
    assert_eq!(hash, AccountHash::of("dev@example.com"));
    assert_ne!(hash, AccountHash::of("ops@example.com"));
}

#[test]
fn raw_credentials_cannot_enter_usage_records_as_hashes() {
    for value in ["dev@example.com", "sk-secret", ""] {
        assert!(
            serde_json::from_value::<AccountHash>(value.into()).is_err(),
            "{value}"
        );
    }
    assert_eq!(Account::new(Login::ApiKey, "  "), None);
}
