use shoal_protocol::launches::Launch;

use super::forget_settled_answers;

/// A start placed again takes back what the machine that dropped out
/// offered, and keeps what every machine reads alike.
#[test]
fn a_start_placed_again_forgets_the_answers_of_the_machine_that_dropped_out() {
    let given = Launch {
        repository: Some("app".into()),
        ..Launch::default()
    };
    let mut answered = Launch {
        repository: Some("repo-1".into()),
        mode: Some("remote".into()),
        agent: Some(shoal_protocol::agent::Agent::unchecked("only-there".into())),
        branch: Some("picked".into()),
        replace: true,
        ..given.clone()
    };
    forget_settled_answers(&mut answered, &given);
    assert_eq!(
        (
            answered.mode,
            answered.agent,
            answered.branch,
            answered.replace
        ),
        (None, None, None, false)
    );
    assert_eq!(answered.repository.as_deref(), Some("repo-1"));
}
