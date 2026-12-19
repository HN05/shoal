use super::*;
use crate::test_support::{Route, Server, agent_on, json_reply, repo_on, routed};
use serde_json::{Value, json};
use shoal_forge_types::{backends::ForgeKind, conventions::labels::uses::LabelUses};

fn totals(issues: Option<u64>, pulls: Option<u64>) -> Vec<Route> {
    let reply = |total: Option<u64>| {
        let headers = total.map(|total| format!("X-Total-Count: {total}"));
        (200, headers.into_iter().collect(), b"[]".to_vec())
    };
    vec![
        ("GET", "type=issues", reply(issues)),
        ("GET", "type=pulls", reply(pulls)),
    ]
}

fn forgejo(name: &str, color: &str, uses: Vec<Route>) -> Server {
    let mut routes = uses;
    routes.push((
        "GET",
        "/repos/team/repo/labels",
        json_reply(json!([{"id": 7, "name": name, "color": color, "description": ""}])),
    ));
    routes.push((
        "DELETE",
        "/repos/team/repo/labels/7",
        (204, Vec::new(), Vec::new()),
    ));
    routed(routes)
}

async fn planned(server: &Server, kind: ForgeKind, path: &str, name: &str) -> Result<DeletionPlan> {
    let repo = repo_on(server, kind, path);
    repo.plan_label_deletion(&agent_on(server, "agent"), name)
        .await
}

fn deletes(server: &Server) -> Vec<String> {
    (server.received().into_iter())
        .filter(|received| received.line.starts_with("DELETE "))
        .map(|received| received.line)
        .collect()
}

fn refusal(error: &anyhow::Error) -> Option<&LabelRefusal> {
    error.downcast_ref()
}

#[tokio::test]
async fn forgejo_counts_open_issues_and_prs_apart_beyond_the_search_limit() {
    let server = forgejo("area/cli tools", "0052cc", totals(Some(1500), Some(3)));
    let plan = planned(&server, ForgeKind::Forgejo, "team/repo", "area/cli tools").await;
    let plan = plan.unwrap();
    assert_eq!(
        (plan.label.id.get(), plan.uses),
        (
            7,
            LabelUses {
                open_issues: 1500,
                open_prs: 3,
            }
        )
    );
    let lines: Vec<_> = server
        .received()
        .into_iter()
        .map(|received| received.line)
        .collect();
    assert!(
        lines.iter().any(|line| line.contains(
            "/repos/team/repo/issues?state=open&type=pulls&labels=area%2Fcli%20tools&limit=1"
        )),
        "{lines:?}"
    );
    assert!(deletes(&server).is_empty());
}

#[tokio::test]
async fn a_count_the_forge_cannot_complete_fails() {
    let server = forgejo("bug", "e11d21", totals(Some(2), None));
    let refused = planned(&server, ForgeKind::Forgejo, "team/repo", "bug").await;
    let refused = refused.unwrap_err();
    assert!(
        matches!(refusal(&refused), Some(LabelRefusal::Uncounted { .. })),
        "{refused:#}"
    );
    let server = forgejo("a,b", "e11d21", totals(Some(2), Some(2)));
    let refused = planned(&server, ForgeKind::Forgejo, "team/repo", "a,b").await;
    let refused = refused.unwrap_err();
    assert!(
        matches!(refusal(&refused), Some(LabelRefusal::Uncounted { .. })),
        "{refused:#}"
    );
}

#[tokio::test]
async fn github_counts_through_the_label_connections() {
    let server = routed(vec![
        (
            "GET",
            "/repos/team/repo/labels",
            json_reply(json!([{"id": 4, "name": "Bug", "color": "d73a4a"}])),
        ),
        (
            "POST",
            "/graphql",
            json_reply(json!({"data": {"repository": {"label": {
                "issues": {"totalCount": 2400},
                "pullRequests": {"totalCount": 5},
            }}}})),
        ),
    ]);
    let plan = planned(&server, ForgeKind::GitHub, "team/repo", "bug").await;
    let plan = plan.unwrap();
    assert_eq!(
        (plan.label.label.name.as_str(), plan.uses),
        (
            "Bug",
            LabelUses {
                open_issues: 2400,
                open_prs: 5,
            }
        )
    );
    let query = server
        .received()
        .into_iter()
        .find(|received| received.line.starts_with("POST "))
        .map(|received| serde_json::from_str::<Value>(&received.body).unwrap());
    assert_eq!(
        query.unwrap()["variables"],
        json!({"owner": "team", "name": "repo", "label": "Bug"})
    );
}

fn gitlab(name: &'static str, pulls: Option<u64>) -> Server {
    let headers = pulls.map(|total| format!("X-Total: {total}"));
    routed(vec![
        (
            "GET",
            "/projects/group%2Frepo/labels",
            json_reply(
                json!([{"id": 3, "name": name, "color": "#ededed", "is_project_label": true}]),
            ),
        ),
        (
            "GET",
            "/issues_statistics?scope=all&labels=",
            json_reply(
                json!({"statistics": {"counts": {"all": 30000, "closed": 18000, "opened": 12000}}}),
            ),
        ),
        (
            "GET",
            "/merge_requests?state=opened&labels=",
            (200, headers.into_iter().collect(), b"[]".to_vec()),
        ),
    ])
}

#[tokio::test]
async fn gitlab_counts_issues_by_statistics_and_merge_requests_by_their_total() {
    let server = gitlab("priority::high", Some(8));
    let plan = planned(&server, ForgeKind::GitLab, "group/repo", "priority::high").await;
    assert_eq!(
        plan.unwrap().uses,
        LabelUses {
            open_issues: 12000,
            open_prs: 8,
        }
    );
    let server = gitlab("bug", None);
    let refused = planned(&server, ForgeKind::GitLab, "group/repo", "bug").await;
    let refused = refused.unwrap_err();
    assert!(
        matches!(refusal(&refused), Some(LabelRefusal::Uncounted { .. })),
        "{refused:#}"
    );
    let server = gitlab("None", Some(1));
    let refused = planned(&server, ForgeKind::GitLab, "group/repo", "None").await;
    assert!(matches!(
        refusal(&refused.unwrap_err()),
        Some(LabelRefusal::Uncounted { .. })
    ));
}

#[tokio::test]
async fn a_plan_deletes_the_label_it_read() {
    let server = forgejo("bug", "e11d21", totals(Some(2), Some(1)));
    let plan = planned(&server, ForgeKind::Forgejo, "team/repo", "bug").await;
    let repo = repo_on(&server, ForgeKind::Forgejo, "team/repo");
    let account = agent_on(&server, "agent");
    repo.delete_label(&account, plan.unwrap()).await.unwrap();
    let deleted = deletes(&server);
    assert_eq!(deleted.len(), 1);
    assert!(
        deleted[0].ends_with("/repos/team/repo/labels/7"),
        "{deleted:?}"
    );
}

#[tokio::test]
async fn a_plan_whose_label_or_uses_changed_deletes_nothing() {
    let server = forgejo("bug", "e11d21", totals(Some(2), Some(1)));
    let repo = repo_on(&server, ForgeKind::Forgejo, "team/repo");
    let account = agent_on(&server, "agent");
    let plan = planned(&server, ForgeKind::Forgejo, "team/repo", "bug").await;
    let plan = plan.unwrap();
    let mut recolored = plan.clone();
    recolored.label.label.color = "#ededed".into();
    let refused = repo.delete_label(&account, recolored).await.unwrap_err();
    assert_eq!(
        refusal(&refused),
        Some(&LabelRefusal::PlanOutdated { name: "bug".into() })
    );
    let mut fewer = plan;
    fewer.uses.open_issues = 1;
    let refused = repo.delete_label(&account, fewer).await.unwrap_err();
    assert!(
        matches!(refusal(&refused), Some(LabelRefusal::UsesChanged { .. })),
        "{refused:#}"
    );
    assert!(deletes(&server).is_empty());
}

#[tokio::test]
async fn a_plan_for_an_inherited_label_deletes_nothing() {
    let server = forgejo("bug", "e11d21", totals(Some(2), Some(1)));
    let repo = repo_on(&server, ForgeKind::Forgejo, "team/repo");
    let account = agent_on(&server, "agent");
    let plan = planned(&server, ForgeKind::Forgejo, "team/repo", "bug").await;
    let mut inherited = plan.unwrap();
    inherited.label.label.source = LabelSource::Inherited;
    let refused = repo.delete_label(&account, inherited).await.unwrap_err();
    assert_eq!(
        refusal(&refused),
        Some(&LabelRefusal::Inherited { name: "bug".into() })
    );
    assert!(deletes(&server).is_empty());
}

#[tokio::test]
async fn an_inherited_label_has_no_deletion_plan() {
    let server = routed(vec![(
        "GET",
        "/projects/group%2Frepo/labels",
        json_reply(json!([{"id": 3, "name": "area/ci", "is_project_label": false}])),
    )]);
    let refused = planned(&server, ForgeKind::GitLab, "group/repo", "area/ci").await;
    assert_eq!(
        refusal(&refused.unwrap_err()),
        Some(&LabelRefusal::Inherited {
            name: "area/ci".into()
        })
    );
}
