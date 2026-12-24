use super::committed;
use shoal_forge_types::items::action::MergeMethod;
use std::path::Path;

const QUEUE: &str =
    "[merge]\nmethod = 'squash'\n[merge.queue]\nenabled = true\nchecks = ['ci / test (push)']";

fn read(text: &str) -> anyhow::Result<super::Committed> {
    committed(Path::new(".shoal.toml"), text)
}

#[test]
fn a_committed_file_sets_the_queue_over_the_built_in_defaults() {
    let read_queue = read(QUEUE).unwrap();
    assert!(read_queue.merge.queue.enabled);
    assert_eq!(read_queue.merge.method, Some(MergeMethod::Squash));
    let empty = read("").unwrap();
    assert!(!empty.merge.queue.enabled);
    assert!(empty.sensitive.is_empty());

    let elsewhere = read(&format!("[sleep]\nnewer = true\n{QUEUE}")).unwrap();
    assert!(
        elsewhere.merge.queue.enabled,
        "a setting outside [merge] and [conflicts] is skipped"
    );
    for refused in [format!("{QUEUE}\nnewer = true"), "[merge\n".to_owned()] {
        let error = read(&refused).unwrap_err().to_string();
        assert!(error.contains(".shoal.toml"), "{error}");
    }
}

#[test]
fn a_committed_file_lists_the_sensitive_files_or_refuses_a_rejected_list() {
    let listed = read(&format!(
        "{QUEUE}\n[conflicts]\nsensitive = ['migrations/*.sql']"
    ))
    .unwrap();
    assert_eq!(listed.sensitive, ["migrations/*.sql"]);
    for refused in [
        "[conflicts]\nsensitive = ['/migrations']",
        "[conflicts]\nnewer = true",
    ] {
        let error = read(refused).unwrap_err().to_string();
        assert!(error.contains(".shoal.toml"), "{refused}: {error}");
    }
}
