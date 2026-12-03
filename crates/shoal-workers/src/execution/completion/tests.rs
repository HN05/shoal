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
