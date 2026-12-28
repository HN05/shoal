use shoal_forge_types::ci::{JobState, checks::CommitCheck};

use super::check_at_fault;

fn check(name: &str, state: JobState) -> CommitCheck {
    CommitCheck {
        name: name.into(),
        state,
        target: String::new(),
    }
}

#[test]
fn a_failed_gating_check_is_at_fault_before_a_cancelled_one() {
    let gating = ["rust".to_owned(), "spec".to_owned(), "scripts".to_owned()];
    let cancelled = check("rust", JobState::Cancelled);
    let failed = check("spec", JobState::Failed);
    let others = [
        check("docs", JobState::Failed),
        check("scripts", JobState::Finished),
    ];
    let at_fault = |checks: &[&CommitCheck]| {
        let checks = others.iter().chain(checks.iter().copied());
        check_at_fault(checks.cloned().collect(), &gating)
    };

    assert_eq!(at_fault(&[]), None);
    assert_eq!(at_fault(&[&cancelled]), Some(cancelled.clone()));
    assert_eq!(at_fault(&[&cancelled, &failed]), Some(failed.clone()));
}
