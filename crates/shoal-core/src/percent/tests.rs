use super::*;

#[test]
fn only_the_unreserved_bytes_stay_as_they_are() {
    assert_eq!(
        encoded("/a b/ä+%_.-~".as_bytes()),
        "%2Fa%20b%2F%C3%A4%2B%25_.-~"
    );
    assert_eq!(encoded(b"AZaz09"), "AZaz09");
}
