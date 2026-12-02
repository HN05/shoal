use super::*;
use crate::issue::details::Details;

const ISSUE: &str = "https://forge.example/team/repo/issues/12";

fn details(assignee: Option<&str>, linked_by: Option<Actor>) -> Details {
    Details {
        assignee: assignee.map(str::to_owned),
        linked_by,
        ..Details::default()
    }
}

fn by_space(space: &str, details: Details) -> Linked<SpaceId> {
    Linked {
        key: space.into(),
        details,
    }
}

fn by_issue(number: u32, details: Details) -> Linked<ItemRef> {
    Linked {
        key: format!("https://forge.example/team/repo/issues/{number}")
            .parse()
            .unwrap(),
        details,
    }
}

#[test]
fn only_a_space_someone_assigned_works_the_issue() {
    let linked = vec![
        by_space("worker", details(None, Some(Actor::Agent))),
        by_space("handed", details(Some("octocat"), None)),
    ];
    let linkers = linkers(linked);
    let worked: Vec<_> = linkers
        .iter()
        .map(|l| (l.id.as_str(), l.assigner))
        .collect();
    assert_eq!(worked, [("worker", Actor::Agent)]);
}

#[test]
fn a_login_stands_for_its_user_in_any_letter_case() {
    let linked = [by_space("a", details(Some("OctoCat"), None))];
    assert!(stands_for(&linked, "octocat"));
    assert!(!stands_for(&linked, "someone"));
    assert!(!stands_for(
        &[by_space("b", details(None, Some(Actor::User)))],
        "octocat"
    ));
}

#[test]
fn worked_and_agent_assigned_issues_follow_who_assigned_them() {
    let linked = || {
        vec![
            by_issue(1, details(None, Some(Actor::Agent))),
            by_issue(2, details(None, Some(Actor::User))),
            by_issue(3, details(None, None)),
        ]
    };
    let numbers = |urls: Vec<ItemRef>| -> Vec<String> {
        urls.iter()
            .map(|url| url.url().rsplit('/').next().unwrap().to_owned())
            .collect()
    };
    assert_eq!(numbers(worked(linked())), ["1", "2"]);
    assert_eq!(numbers(agents_assigned(linked())), ["1"]);
}

#[test]
fn a_space_stands_for_its_users_login_and_the_agent_account_it_was_assigned() {
    let linked = vec![
        by_issue(12, details(Some("OctoCat"), Some(Actor::Agent))),
        by_issue(13, details(Some("octocat"), None)),
    ];
    let added = HashSet::from([(ISSUE.to_owned(), "octocat".to_owned())]);
    let assignees: Vec<_> = (assignees(linked, &added).into_iter())
        .map(|a| (a.url.url().to_owned(), a.account, a.added))
        .collect();
    let other = "https://forge.example/team/repo/issues/13".to_owned();
    assert_eq!(
        assignees,
        [
            (ISSUE.to_owned(), Actor::User, true),
            (ISSUE.to_owned(), Actor::Agent, false),
            (other, Actor::User, false),
        ]
    );
}
