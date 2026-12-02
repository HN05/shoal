use super::*;

fn kept(name: &str, key: &str, expires_at: i64) -> KeptKey {
    KeptKey {
        scope: "global".to_owned(),
        name: name.to_owned(),
        key: key.to_owned(),
        expires_at: UnixTime::from_seconds(expires_at),
    }
}

#[test]
fn a_key_expires_once_its_window_ends() {
    let keys = [kept("nightly", "a", 10), kept("nightly", "b", 20)];
    let gone: Vec<_> = expired(&keys, UnixTime::from_seconds(10))
        .map(|key| &key.key)
        .collect();
    assert_eq!(gone, ["a"]);
}

#[test]
fn a_key_is_live_only_for_its_own_trigger_within_its_window() {
    let keys = [kept("nightly", "a", 20)];
    let at = UnixTime::from_seconds;
    assert!(is_live(&keys, ("global", "nightly", "a"), at(19)));
    assert!(!is_live(&keys, ("global", "nightly", "a"), at(20)));
    assert!(!is_live(&keys, ("global", "weekly", "a"), at(19)));
    assert!(!is_live(&keys, ("repo", "nightly", "a"), at(19)));
}
