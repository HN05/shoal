use super::*;

#[test]
fn a_fingerprint_tells_keys_apart_without_naming_them() {
    let key = "sk-gateway-secret";
    let fingerprint = fingerprint(key);
    assert_eq!(fingerprint, super::fingerprint(key));
    assert_ne!(fingerprint, super::fingerprint("sk-other-secret"));
    let text = serde_json::to_string(&fingerprint).unwrap();
    assert!(!text.contains(key), "{text}");
}
