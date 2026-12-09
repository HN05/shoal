use super::*;

#[test]
fn tokens_are_bearer_or_basic_with_an_email() {
    assert_eq!(Bitbucket.authorization("abc", None), "Bearer abc");
    assert_eq!(
        Bitbucket.authorization("abc", Some("me@example.com")),
        format!("Basic {}", BASE64.encode("me@example.com:abc"))
    );
}
