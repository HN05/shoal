use super::*;

fn labels(names: &[&str]) -> JobLabels {
    names.iter().map(|name| (*name).to_owned()).collect()
}

#[test]
fn order_and_repetition_do_not_tell_labels_apart() {
    assert_eq!(
        labels(&["shoal", "linux", "shoal"]),
        labels(&["linux", "shoal"])
    );
    assert_ne!(labels(&["shoal", "linux"]), labels(&["shoal"]));
}

#[test]
fn stored_labels_read_as_the_same_set() {
    let stored: JobLabels = serde_json::from_str(r#"["shoal","linux","shoal"]"#).unwrap();
    assert_eq!(stored, labels(&["linux", "shoal"]));
    assert_eq!(
        serde_json::to_string(&stored).unwrap(),
        r#"["linux","shoal"]"#
    );
}
