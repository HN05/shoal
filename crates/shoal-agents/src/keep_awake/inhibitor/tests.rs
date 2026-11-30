use super::*;

#[tokio::test]
async fn an_inhibitor_lasts_until_its_input_closes() {
    // The command reads the input the daemon holds, then the script reports
    // its end.
    let script = "\"$@\"; echo released >&2";
    let mut inhibitor = Inhibitor::start(&["sh", "-c", script, "inhibitor"])
        .await
        .unwrap();
    assert!(inhibitor.child.try_wait().unwrap().is_none());
    drop(inhibitor._input.take());
    let ended = inhibitor.ended().await.to_string();
    assert!(ended.contains("released"), "{ended}");
}

#[tokio::test]
async fn an_inhibitor_starts_once_its_lock_is_granted() {
    let granted = tempfile::NamedTempFile::new().unwrap();
    let path = granted.path().to_str().unwrap();
    // The platform takes its time, then records the grant as it runs the
    // command.
    let script = "sleep 0.5; echo granted > \"$0\"; exec \"$@\"";
    let inhibitor = Inhibitor::start(&["sh", "-c", script, path]).await.unwrap();
    let recorded = std::fs::read_to_string(path).unwrap();
    assert_eq!(recorded.trim(), "granted");
    inhibitor.end().await;
}

#[tokio::test]
async fn a_refused_inhibitor_reports_why() {
    let refused = Inhibitor::start(&["sh", "-c", "echo denied >&2; exit 1"])
        .await
        .err()
        .unwrap()
        .to_string();
    assert!(refused.contains("denied"), "{refused}");
    let missing = Inhibitor::start(&["/nonexistent/shoal-inhibitor"])
        .await
        .err()
        .unwrap();
    assert!(
        format!("{missing:#}").contains("/nonexistent/shoal-inhibitor"),
        "{missing:#}"
    );
}

#[tokio::test]
async fn an_inhibitor_writing_past_the_pipe_is_drained_and_bounded() {
    // More than a pipe holds: an undrained inhibitor would block before exiting.
    let script = "yes denied | head -c 1000000 >&2; exit 3";
    let refused = Inhibitor::start(&["sh", "-c", script]).await.err().unwrap();
    let refused = refused.to_string();
    assert!(
        refused.len() < shoal_subprocess::MAX_DIAGNOSTIC_CHARS + 100,
        "{}",
        refused.len()
    );
}
