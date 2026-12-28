use super::*;

fn refused(text: &str) -> bool {
    refusal(&Path::parse_all(text).unwrap().remove(0)).is_some()
}

#[test]
fn a_watch_follows_leases_and_history_but_no_catalog() {
    for text in ["s3/catalog", "s3/catalog/ports", "s/catalog/sims/phone"] {
        assert!(refused(text), "{text}");
    }
    for text in ["s3/ports", "s3/history/sims", "m/history", "s3/name", "s3"] {
        assert!(!refused(text), "{text}");
    }
}
