use super::*;

const USER: Option<&Caller> = None;

fn agent() -> Caller {
    Caller::of_space("space".into())
}

#[test]
fn only_a_scoped_caller_waits_for_a_lease_that_requires_approval() {
    let agent = agent();
    assert!(Some(&agent).needs_approval(true));
    assert!(!Some(&agent).needs_approval(false));
    assert!(!USER.needs_approval(true));
    assert!(!USER.needs_approval(false));
}

#[test]
fn a_scoped_caller_acts_as_an_agent_and_the_user_as_the_user() {
    assert_eq!(Some(&agent()).actor(), Actor::Agent);
    assert_eq!(USER.actor(), Actor::User);
}

#[test]
fn only_the_users_scope_reaches_every_space_unasked() {
    assert!(!Some(&agent()).reaches_every_space());
    assert!(USER.reaches_every_space());
}
