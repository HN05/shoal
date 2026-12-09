use std::os::unix::fs::PermissionsExt as _;

use shoal_protocol::executions::{AccountFingerprint, UpstreamAccount};

use super::*;

fn key(model: &str) -> LimitKey {
    LimitKey {
        account: Some(UpstreamAccount {
            upstream: "https://gateway".into(),
            account: AccountFingerprint::of_digest("abc".into()),
        }),
        model: Some(model.into()),
    }
}

fn request(body: &str) -> StoredRequest {
    serde_json::from_value(serde_json::json!({
        "method": "POST",
        "path_and_query": "/v1/messages",
        "headers": [],
        "body": body,
    }))
    .unwrap()
}

#[test]
fn a_kept_request_replaces_the_last_of_its_key_and_only_the_user_reads_it() {
    let state = tempfile::tempdir().unwrap();
    let dir = state.path().join("refused-requests");
    let execution = ExecutionId::generate();
    keep(&dir, &execution, &key("opus"), &request("first")).unwrap();
    keep(&dir, &execution, &key("opus"), &request("second")).unwrap();
    assert_eq!(
        read(&dir, &execution, &key("opus")).unwrap(),
        Some(request("second"))
    );
    assert_eq!(read(&dir, &execution, &key("haiku")).unwrap(), None);
    let execution_dir = dir.join(execution.as_str());
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&execution_dir), 0o700);
    let file = fs::read_dir(&execution_dir)
        .unwrap()
        .next()
        .unwrap()
        .unwrap();
    assert_eq!(mode(&file.path()), 0o600);
}

#[test]
fn a_lifted_key_and_a_gone_execution_take_their_requests_along() {
    let state = tempfile::tempdir().unwrap();
    let dir = state.path().join("refused-requests");
    let (first, second) = (ExecutionId::generate(), ExecutionId::generate());
    for execution in [&first, &second] {
        keep(&dir, execution, &key("opus"), &request("{}")).unwrap();
        keep(&dir, execution, &key("haiku"), &request("{}")).unwrap();
    }
    remove_key(&dir, &key("opus")).unwrap();
    assert!(!kept(&dir, &first, &key("opus")) && !kept(&dir, &second, &key("opus")));
    assert!(kept(&dir, &first, &key("haiku")));
    remove_execution(&dir, &first).unwrap();
    assert_eq!(executions(&dir).unwrap(), [second]);
}
