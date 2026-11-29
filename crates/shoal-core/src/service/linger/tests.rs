use super::*;

#[test]
fn reads_the_linger_property() {
    assert_eq!(linger("Linger=no\n"), Some(false));
    assert_eq!(linger("Linger=yes\n"), Some(true));
    assert_eq!(linger(""), None);
}
