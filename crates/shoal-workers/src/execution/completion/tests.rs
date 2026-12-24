use std::time::Duration;

use super::*;

#[test]
fn a_wrappers_failure_ends_with_exit_code_1_and_its_error_chain() {
    let error = anyhow::anyhow!("No such file or directory").context("launch workspace command");
    let end = End::of(&Err(error));
    assert_eq!(end.code, 1);
    assert_eq!(
        end.error.as_deref(),
        Some("launch workspace command: No such file or directory")
    );
}

#[test]
fn a_long_failure_keeps_its_start_and_end_within_the_limit() {
    let cause = format!("{}the cause", "x".repeat(ERROR_LIMIT));
    let error = anyhow::anyhow!(cause).context("the step");
    let text = End::failed(&error).error.unwrap_or_default();
    assert!(text.len() <= ERROR_LIMIT, "{} bytes", text.len());
    assert!(text.starts_with("the step: "), "{text}");
    assert!(text.ends_with("the cause"), "{text}");
}

#[test]
fn a_commands_exit_reports_no_error() {
    let end = End::of(&Ok(3));
    assert_eq!((end.code, end.error), (3, None));
}

#[tokio::test(start_paused = true)]
async fn a_completion_a_machine_stall_held_with_its_daemon_waits_for_the_acknowledgement() {
    let (client, mut daemon) = tokio::net::UnixStream::pair().unwrap();
    let (reader, writer) = client.into_split();
    let mut link = Link::new(tokio::io::BufReader::new(reader), writer);
    let stall = 2 * timing::COMPLETION_ACK_TIMEOUT;
    let acknowledging = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(500)).await;
        tokio::time::advance(stall).await;
        tokio::time::sleep(Duration::from_secs(5)).await;
        crate::protocol::write(&mut daemon, &Control::Finished { complete: true })
            .await
            .unwrap();
        daemon
    });
    let waiting = tokio::time::Instant::now();
    let mode = Mode::Setup { worktree: None };
    let complete = report_completion(&mut link, End::exited(0), None, &mode).await;
    assert!(complete.unwrap());
    assert!(waiting.elapsed() > stall);
    acknowledging.await.unwrap();
}
