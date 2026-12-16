use super::*;
use crate::test_support::{Reply, Server, agent_on, repo_on};
use serde_json::json;
use shoal_forge_types::backends::ForgeKind;

fn label(name: &str, color: &str, exclusive: bool, source: LabelSource) -> Label {
    Label {
        name: name.into(),
        description: String::new(),
        color: color.into(),
        exclusive,
        source,
    }
}

fn serving(routes: Vec<(&'static str, serde_json::Value)>) -> Server {
    Server::start(move |received| -> Reply {
        let route = routes.iter().find(|(path, _)| received.line.contains(path));
        match route {
            Some((_, body)) => (200, Vec::new(), body.to_string().into()),
            None => (404, Vec::new(), br#"{"message": "Not Found"}"#.to_vec()),
        }
    })
}

async fn listed(server: &Server, kind: ForgeKind, path: &str) -> Result<Vec<Label>> {
    let repo = repo_on(server, kind, path);
    repo.labels(&agent_on(server, "token")).await
}

#[test]
fn labels_read_descriptions_and_exclusivity_per_forge() {
    let own = |label| Listed {
        label,
        source: LabelSource::Repository,
    };
    let forgejo = ForgeRepo::parse("https://forge.example/team/repo").unwrap();
    let read = forgejo.label(&own(
        json!({"name": "type/bug", "description": "Broken", "exclusive": true}),
    ));
    assert_eq!(
        read.map(|label| (label.description, label.exclusive)),
        Some(("Broken".into(), true))
    );
    let github = ForgeRepo::parse("git@github.com:team/repo.git").unwrap();
    let read = github.label(&own(json!({"name": "bug", "description": null})));
    let read = read.unwrap();
    assert_eq!((read.description.as_str(), read.exclusive), ("", false));
    let gitlab = ForgeRepo::parse("git@gitlab.com:group/repo.git").unwrap();
    let scoped = gitlab.label(&own(json!({"name": "priority::high"})));
    assert!(scoped.unwrap().exclusive);
    assert!(
        !gitlab
            .label(&own(json!({"name": "bug"})))
            .unwrap()
            .exclusive
    );
    assert_eq!(forgejo.label(&own(json!({"id": 3}))), None);
}

#[tokio::test]
async fn gitlab_marks_group_labels_inherited() {
    let server = serving(vec![(
        "/projects/group%2Frepo/labels",
        json!([
            {"name": "bug", "color": "#D9534F", "is_project_label": true},
            {"name": "priority::high", "color": "#428bca", "is_project_label": false},
        ]),
    )]);
    let labels = listed(&server, ForgeKind::GitLab, "group/repo").await;
    assert_eq!(
        labels.unwrap(),
        [
            label("bug", "#d9534f", false, LabelSource::Repository),
            label("priority::high", "#428bca", true, LabelSource::Inherited),
        ]
    );
}

#[tokio::test]
async fn forgejo_marks_organization_labels_inherited() {
    let server = serving(vec![
        (
            "/repos/team/repo/labels",
            json!([{"name": "bug", "color": "e11d21", "exclusive": false}]),
        ),
        (
            "/orgs/team/labels",
            json!([
                {"name": "area/cli", "color": "0052CC", "exclusive": true},
            ]),
        ),
        ("/orgs/team", json!({"username": "team"})),
    ]);
    let labels = listed(&server, ForgeKind::Forgejo, "team/repo").await;
    assert_eq!(
        labels.unwrap(),
        [
            label("bug", "#e11d21", false, LabelSource::Repository),
            label("area/cli", "#0052cc", true, LabelSource::Inherited),
        ]
    );
}

#[tokio::test]
async fn github_lists_only_repository_labels() {
    let server = serving(vec![(
        "/repos/team/repo/labels",
        json!([{"name": "bug", "color": "f29513"}]),
    )]);
    let labels = listed(&server, ForgeKind::GitHub, "team/repo").await;
    assert_eq!(
        labels.unwrap(),
        [label("bug", "#f29513", false, LabelSource::Repository)]
    );
}

#[tokio::test]
async fn a_repository_without_labels_lists_none() {
    let server = serving(vec![("/projects/group%2Frepo/labels", json!([]))]);
    let labels = listed(&server, ForgeKind::GitLab, "group/repo").await;
    assert_eq!(labels.unwrap(), []);
}

#[tokio::test]
async fn bitbucket_refuses_the_list_without_asking_it() {
    let server = serving(Vec::new());
    let refused = listed(&server, ForgeKind::Bitbucket, "team/repo").await;
    let message = format!("{:#}", refused.unwrap_err());
    assert!(message.contains("Bitbucket has no labels"), "{message}");
    assert!(server.received().is_empty());
}
