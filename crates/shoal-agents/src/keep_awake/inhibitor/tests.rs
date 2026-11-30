use super::*;

#[tokio::test]
async fn an_inhibitor_lasts_until_its_input_closes() {
    // `cat` reads the input the daemon holds, then the script reports its end.
    let mut inhibitor = Inhibitor::start(&["sh", "-c", "$0; echo released >&2"]).unwrap();
    assert!(inhibitor.child.try_wait().unwrap().is_none());
    drop(inhibitor._input.take());
    let ended = inhibitor.ended().await.to_string();
    assert!(ended.contains("released"), "{ended}");
}

#[tokio::test]
async fn a_failed_inhibitor_reports_why() {
    let mut inhibitor = Inhibitor::start(&["sh", "-c", "echo denied >&2; exit 1"]).unwrap();
    let ended = inhibitor.ended().await.to_string();
    assert!(ended.contains("denied"), "{ended}");
    let missing = Inhibitor::start(&["/nonexistent/shoal-inhibitor"])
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
    let mut inhibitor = Inhibitor::start(&["sh", "-c", script]).unwrap();
    let ended = tokio::time::timeout(Duration::from_secs(60), inhibitor.ended())
        .await
        .expect("the inhibitor's exit is seen")
        .to_string();
    assert!(
        ended.len() < shoal_subprocess::MAX_DIAGNOSTIC_CHARS + 100,
        "{}",
        ended.len()
    );
}
