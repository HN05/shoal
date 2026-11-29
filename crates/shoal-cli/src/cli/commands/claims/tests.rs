use super::*;
use crate::cli::output::json_error;

#[test]
fn an_unconfirmed_claim_keeps_its_code_and_names_yes() {
    let refusal = RemoteError {
        code: ErrorCode::IssueWorked,
        message: "issue 7 is already worked by space 2 \"first\"".into(),
    };

    let failed = json_error(&unconfirmed(refusal).into());

    assert_eq!(failed.error.code, "issue_worked");
    assert!(
        failed.error.message.contains("--yes"),
        "{}",
        failed.error.message
    );
}
