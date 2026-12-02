use super::*;

pub(super) fn details() -> Vec<Details> {
    vec![
        Details {
            title: Some("Fix the login".to_owned()),
            error: Some("the forge refused the issue".to_owned()),
            assignee: Some("octocat".to_owned()),
            linked_by: Some(Actor::Agent),
        },
        Details {
            title: None,
            error: None,
            assignee: None,
            linked_by: Some(Actor::User),
        },
        Details::default(),
    ]
}

#[test]
fn an_agents_assignment_stays_the_agents() {
    let agents = Details::assigned(Some("Fix".to_owned()), Actor::Agent);
    let again = agents.reassigned(None, Actor::User);
    assert_eq!(again.linked_by, Some(Actor::Agent));
    assert_eq!(again.title.as_deref(), Some("Fix"));
}

#[test]
fn an_agent_takes_over_the_users_assignment() {
    let users = Details::assigned(None, Actor::User);
    let again = users.reassigned(Some("Fix".to_owned()), Actor::Agent);
    assert_eq!(again.linked_by, Some(Actor::Agent));
    assert_eq!(again.title.as_deref(), Some("Fix"));
}
