use crate::protocol::{ErrorCode, RemoteError};

use super::{acknowledgement_question, unproven};

fn refusal(code: ErrorCode) -> RemoteError {
    RemoteError {
        code,
        message: "execution e1 cannot be proven ended".into(),
    }
}

#[test]
fn only_an_unproven_stop_asks_to_be_acknowledged() {
    let refused = anyhow::Error::new(refusal(ErrorCode::UnprovenStop));
    assert!(unproven(&refused).is_some());
    let other = anyhow::Error::new(refusal(ErrorCode::NotFound));
    assert!(unproven(&other).is_none());
    assert!(unproven(&anyhow::anyhow!("connection lost")).is_none());
}

#[test]
fn a_stop_asks_with_the_daemons_reason_unless_yes_confirmed_it() {
    let refused = refusal(ErrorCode::UnprovenStop);
    let question = acknowledgement_question(&refused, false).expect("a question");
    assert!(question.contains(&refused.message), "{question}");
    assert_eq!(acknowledgement_question(&refused, true), None);
}
