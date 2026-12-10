use super::Base64;

#[test]
fn base64_goes_as_its_text() {
    let encoded = Base64::encode(b"shoal");
    assert_eq!(serde_json::to_string(&encoded).unwrap(), r#""c2hvYWw=""#);
    let decoded: Base64 = serde_json::from_str(r#""c2hvYWw=""#).unwrap();
    assert_eq!(decoded.decode().unwrap(), b"shoal");
}
