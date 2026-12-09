use serde_json::json;

use super::*;
use crate::{
    items::dependency::DependencyRequests,
    test_support::{Reply, Server, agent_on, repo_on},
};
use shoal_forge_types::backends::ForgeKind;

#[test]
fn listed_blockers_are_the_is_blocked_by_links_with_their_ids() {
    let link = json!({"issue_link_id": 77, "iid": 3, "state": "closed",
        "link_type": "is_blocked_by", "title": "Crash",
        "web_url": "https://gitlab.example/group/sub/project/-/issues/3"});
    assert_eq!(
        listed(&link).unwrap(),
        Listed {
            path: "group/sub/project".into(),
            kind: LinkKind::Issue,
            number: 3,
            title: "Crash".into(),
            open: false,
            id: Some(77),
        }
    );
    let open = json!({"issue_link_id": 78, "iid": 4, "state": "opened",
        "web_url": "https://gitlab.com/g/p/-/work_items/4"});
    let open = listed(&open).unwrap();
    assert_eq!((open.path.as_str(), open.open), ("g/p", true));
}

#[test]
fn an_added_blocker_is_an_is_blocked_by_link_to_its_project() {
    let repo = ForgeRepo::on(
        ForgeKind::GitLab,
        "gitlab.example".into(),
        "team/repo",
        "https",
    );
    let repo = repo.unwrap();
    let mut other = repo.clone();
    other.path = "group/sub/project".into();
    let blocker = ItemRef::numbered(&other, LinkKind::Issue, 3).unwrap();
    let request = add_request(&repo, IssueNumber::new(4), &blocker);
    assert_eq!(request.method, HttpMethod::Post);
    assert!(
        request.endpoint.ends_with("/issues/4/links"),
        "{}",
        request.endpoint
    );
    assert_eq!(
        request.body,
        Some(
            json!({"target_project_id": "group/sub/project", "target_issue_iid": 3,
            "link_type": "is_blocked_by"})
        )
    );
}

#[test]
fn a_plan_without_blocking_links_refuses_them() {
    let refusal = |status, message: &str| Refusal {
        status,
        message: message.into(),
    };
    assert_eq!(
        unrecordable(&refusal(
            403,
            "Blocked issues not available for current license"
        )),
        Some(Unrecordable::Plan)
    );
    assert_eq!(unrecordable(&refusal(403, "403 Forbidden")), None);
}

#[tokio::test]
async fn listing_keeps_only_blocking_links_by_their_direction() {
    let links = json!([
        {"issue_link_id": 1, "iid": 3, "state": "opened", "link_type": "is_blocked_by",
            "web_url": "https://gitlab.example/team/repo/-/issues/3"},
        {"issue_link_id": 2, "iid": 5, "state": "opened", "link_type": "blocks",
            "web_url": "https://gitlab.example/team/repo/-/issues/5"},
        {"issue_link_id": 3, "iid": 6, "state": "opened", "link_type": "relates_to",
            "web_url": "https://gitlab.example/team/repo/-/issues/6"},
    ]);
    let server = Server::start(move |_| -> Reply { (200, Vec::new(), links.to_string().into()) });
    let repo = repo_on(&server, ForgeKind::GitLab, "team/repo");
    let account = agent_on(&server, "token");
    let listed = repo.issue_dependencies(&account, IssueNumber::new(4)).await;
    let listed = listed.unwrap();
    let numbers: Vec<_> = (listed.iter())
        .map(|dependency| (dependency.blocker.number().get(), dependency.id))
        .collect();
    assert_eq!(numbers, [(3, Some(1))]);
    assert_eq!(listed[0].blocker.repository().host, server.host);
    let before = server.received().len();
    let dependents = repo.issue_dependents(&account, IssueNumber::new(4)).await;
    let dependents = dependents.unwrap().expect("GitLab records dependencies");
    // Both directions come from one read of the links.
    assert_eq!(server.received().len(), before + 1);
    let blocks: Vec<_> = (dependents.blocks.iter())
        .map(|item| item.url.number().get())
        .collect();
    assert_eq!(blocks, [5]);
}
