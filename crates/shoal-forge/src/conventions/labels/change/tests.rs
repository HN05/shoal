use super::*;
use crate::{
    conventions::labels::LabelRequests,
    test_support::{Server, agent_on, json_reply, repo_on, routed},
    transport::memory::Memory,
};
use serde_json::json;
use shoal_forge_types::{
    capability::Unsupported, conventions::labels::LabelRefusal, numbers::LabelId,
};

fn sent(server: &Server, method: &str) -> Vec<(String, Value)> {
    server
        .received()
        .into_iter()
        .filter(|received| received.line.starts_with(&format!("{method} ")))
        .map(|received| {
            let body = serde_json::from_str(&received.body).unwrap_or(Value::Null);
            (received.line, body)
        })
        .collect()
}

fn writes(server: &Server) -> usize {
    ["POST", "PATCH", "PUT", "DELETE"]
        .iter()
        .map(|method| sent(server, method).len())
        .sum()
}

fn refusal(error: &anyhow::Error) -> Option<&LabelRefusal> {
    error.downcast_ref()
}

fn identified(id: u64, name: &str, color: &str, description: &str) -> Identified {
    Identified {
        id: LabelId::new(id),
        label: Label {
            name: name.into(),
            description: description.into(),
            color: color.into(),
            exclusive: false,
            source: LabelSource::Repository,
        },
    }
}

#[tokio::test]
async fn github_creates_a_label_with_the_default_values() {
    let server = routed(vec![
        ("GET", "/repos/team/repo/labels", json_reply(json!([]))),
        (
            "POST",
            "/repos/team/repo/labels",
            json_reply(json!({"id": 9, "name": "area/quay", "color": "ededed", "description": ""})),
        ),
    ]);
    let repo = repo_on(&server, ForgeKind::GitHub, "team/repo");
    let new = NewLabel::named("area/quay");
    let created = repo.create_label(&agent_on(&server, "agent"), &new).await;
    assert_eq!(created.unwrap(), identified(9, "area/quay", "#ededed", ""));
    let posted = sent(&server, "POST");
    assert_eq!(
        posted[0].1,
        json!({"name": "area/quay", "color": "ededed", "description": ""})
    );
}

#[tokio::test]
async fn a_new_label_cannot_take_a_name_another_label_holds() {
    let server = routed(vec![(
        "GET",
        "/repos/team/repo/labels",
        json_reply(json!([{"id": 1, "name": "Bug", "color": "d73a4a"}])),
    )]);
    let repo = repo_on(&server, ForgeKind::GitHub, "team/repo");
    let new = NewLabel::named("bug");
    let refused = repo.create_label(&agent_on(&server, "agent"), &new).await;
    let refused = refused.unwrap_err();
    assert_eq!(
        refusal(&refused),
        Some(&LabelRefusal::Taken {
            name: "bug".into(),
            existing: "Bug".into(),
        })
    );
    assert_eq!(writes(&server), 0);
}

#[tokio::test]
async fn github_edits_a_label_by_its_name_and_keeps_omitted_fields() {
    let server = routed(vec![
        (
            "GET",
            "/repos/team/repo/labels?",
            json_reply(json!([
                {"id": 4, "name": "area/cli tools", "color": "0052cc", "description": "CLI"},
            ])),
        ),
        (
            "PATCH",
            "/repos/team/repo/labels/",
            json_reply(
                json!({"id": 4, "name": "Area/CLI", "color": "0052cc", "description": "CLI"}),
            ),
        ),
    ]);
    let repo = repo_on(&server, ForgeKind::GitHub, "team/repo");
    let target = identified(4, "area/cli tools", "#0052cc", "CLI");
    let edit = LabelEdit {
        name: Some("Area/CLI".into()),
        ..LabelEdit::default()
    };
    let edited = repo
        .edit_label(&agent_on(&server, "agent"), &target, &edit)
        .await;
    assert_eq!(edited.unwrap(), identified(4, "Area/CLI", "#0052cc", "CLI"));
    let patched = sent(&server, "PATCH");
    assert!(
        patched[0]
            .0
            .ends_with("/repos/team/repo/labels/area%2Fcli%20tools"),
        "{}",
        patched[0].0
    );
    assert_eq!(patched[0].1, json!({"new_name": "Area/CLI"}));
}

#[tokio::test]
async fn forgejo_renames_a_label_by_its_id_and_clears_its_description() {
    let server = routed(vec![
        (
            "GET",
            "/repos/team/repo/labels",
            json_reply(json!([
                {"id": 7, "name": "type/bug", "color": "e11d21", "description": "Broken", "exclusive": true},
            ])),
        ),
        (
            "PATCH",
            "/repos/team/repo/labels/7",
            json_reply(
                json!({"id": 7, "name": "type/defect", "color": "#e11d21", "description": "", "exclusive": true}),
            ),
        ),
    ]);
    let repo = repo_on(&server, ForgeKind::Forgejo, "team/repo");
    let mut target = identified(7, "type/bug", "#e11d21", "Broken");
    target.label.exclusive = true;
    let edit = LabelEdit {
        name: Some("type/defect".into()),
        description: Some(String::new()),
        exclusive: Some(true),
        ..LabelEdit::default()
    };
    let edited = repo
        .edit_label(&agent_on(&server, "agent"), &target, &edit)
        .await;
    assert_eq!(edited.unwrap().label.name, "type/defect");
    let patched = sent(&server, "PATCH");
    assert_eq!(
        patched[0].1,
        json!({"name": "type/defect", "description": ""})
    );
    let reads: Vec<_> = sent(&server, "GET")
        .into_iter()
        .map(|(line, _)| line)
        .collect();
    assert!(
        reads.iter().all(|line| !line.ends_with("/version")),
        "{reads:?}"
    );
}

#[tokio::test]
async fn an_edit_of_a_label_that_changed_since_it_was_read_is_refused() {
    let server = routed(vec![(
        "GET",
        "/projects/group%2Frepo/labels",
        json_reply(json!([
            {"id": 3, "name": "bug", "color": "#D73A4A", "description": "", "is_project_label": true},
        ])),
    )]);
    let repo = repo_on(&server, ForgeKind::GitLab, "group/repo");
    let read = identified(3, "bug", "#ededed", "");
    let edit = LabelEdit {
        description: Some("Broken".into()),
        ..LabelEdit::default()
    };
    let agent = agent_on(&server, "agent");
    let planned = repo
        .planned_edit_of(&agent, &read, &edit)
        .await
        .unwrap_err();
    let refused = repo.edit_label(&agent, &read, &edit).await.unwrap_err();
    for refused in [planned, refused] {
        assert_eq!(
            refusal(&refused),
            Some(&LabelRefusal::Changed { name: "bug".into() })
        );
    }
    assert_eq!(writes(&server), 0);
}

#[tokio::test]
async fn gitlab_puts_an_edit_with_a_hash_color() {
    let server = routed(vec![
        (
            "GET",
            "/projects/group%2Frepo/labels",
            json_reply(json!([
                {"id": 3, "name": "priority::high", "color": "#ededed", "description": "", "is_project_label": true},
            ])),
        ),
        (
            "PUT",
            "/projects/group%2Frepo/labels/3",
            json_reply(
                json!({"id": 3, "name": "priority::high", "color": "#D73A4A", "description": "", "is_project_label": true}),
            ),
        ),
    ]);
    let repo = repo_on(&server, ForgeKind::GitLab, "group/repo");
    let mut target = identified(3, "priority::high", "#ededed", "");
    target.label.exclusive = true;
    let edit = LabelEdit {
        color: Some(LabelColor::parse("D73A4A").unwrap()),
        exclusive: Some(true),
        ..LabelEdit::default()
    };
    let edited = repo
        .edit_label(&agent_on(&server, "agent"), &target, &edit)
        .await;
    assert_eq!(edited.unwrap().label.color, "#d73a4a");
    assert_eq!(sent(&server, "PUT")[0].1, json!({"color": "#d73a4a"}));
}

#[tokio::test]
async fn exclusivity_the_forge_cannot_set_is_refused_before_writing() {
    let server = routed(vec![
        ("GET", "/repos/team/repo/labels", json_reply(json!([]))),
        (
            "GET",
            "/projects/group%2Frepo/labels",
            json_reply(json!([])),
        ),
    ]);
    let account = agent_on(&server, "agent");
    let exclusive = NewLabel {
        exclusive: Some(true),
        ..NewLabel::named("priority/high")
    };
    for (kind, path) in [
        (ForgeKind::GitHub, "team/repo"),
        (ForgeKind::GitLab, "group/repo"),
    ] {
        let repo = repo_on(&server, kind, path);
        let refused = repo.create_label(&account, &exclusive).await.unwrap_err();
        let unsupported = refused.downcast_ref::<Unsupported>();
        assert_eq!(
            unsupported.map(|refused| refused.capability),
            Some(Capability::ExclusiveLabels),
            "{refused:#}"
        );
    }
    assert_eq!(writes(&server), 0);
}

#[tokio::test]
async fn gitlab_takes_exclusivity_that_matches_the_name_without_sending_it() {
    let server = routed(vec![
        (
            "GET",
            "/projects/group%2Frepo/labels",
            json_reply(json!([])),
        ),
        (
            "POST",
            "/projects/group%2Frepo/labels",
            json_reply(
                json!({"id": 5, "name": "priority::high", "color": "#ededed", "description": "", "is_project_label": true}),
            ),
        ),
    ]);
    let repo = repo_on(&server, ForgeKind::GitLab, "group/repo");
    let new = NewLabel {
        exclusive: Some(true),
        ..NewLabel::named("priority::high")
    };
    let created = repo.create_label(&agent_on(&server, "agent"), &new).await;
    assert!(created.unwrap().label.exclusive);
    assert_eq!(
        sent(&server, "POST")[0].1,
        json!({"name": "priority::high", "color": "#ededed", "description": ""})
    );
}

fn forgejo_serving(version: &str, created_exclusive: bool) -> Server {
    routed(vec![
        ("GET", "/version", json_reply(json!({"version": version}))),
        ("GET", "/repos/team/repo/labels", json_reply(json!([]))),
        (
            "POST",
            "/repos/team/repo/labels",
            json_reply(
                json!({"id": 2, "name": "kind/bug", "color": "ededed", "description": "", "exclusive": created_exclusive}),
            ),
        ),
    ])
}

#[tokio::test]
async fn forgejo_plans_and_sets_exclusivity_only_where_the_server_serves_it() {
    let new = NewLabel {
        exclusive: Some(true),
        ..NewLabel::named("kind/bug")
    };
    let current = forgejo_serving("7.0.0+gitea-1.22.0", true);
    let repo = repo_on(&current, ForgeKind::Forgejo, "team/repo");
    let created = repo.create_label(&agent_on(&current, "agent"), &new).await;
    assert!(created.unwrap().label.exclusive);
    assert_eq!(sent(&current, "POST")[0].1["exclusive"], true);
    let old = forgejo_serving("1.18.5", false);
    let repo = repo_on(&old, ForgeKind::Forgejo, "team/repo");
    let agent = agent_on(&old, "agent");
    let planned = repo.planned_label(&agent, &new).await.unwrap_err();
    let refused = repo.create_label(&agent, &new).await.unwrap_err();
    for refusal in [planned, refused] {
        assert!(
            refusal.downcast_ref::<Unsupported>().is_some(),
            "{refusal:#}"
        );
    }
    assert_eq!(writes(&old), 0);
}

#[tokio::test]
async fn a_change_the_forge_reports_without_its_exclusivity_fails() {
    let server = forgejo_serving("1.22.0", false);
    let repo = repo_on(&server, ForgeKind::Forgejo, "team/repo");
    let new = NewLabel {
        exclusive: Some(true),
        ..NewLabel::named("kind/bug")
    };
    let failed = repo.create_label(&agent_on(&server, "agent"), &new).await;
    let message = format!("{:#}", failed.unwrap_err());
    assert!(message.contains("left its exclusivity"), "{message}");
}

#[tokio::test]
async fn the_labels_read_after_a_change_ask_the_forge_again() {
    let server = routed(vec![
        (
            "GET",
            "/repos/team/repo/labels",
            (200, vec!["ETag: \"1\"".into()], b"[]".to_vec()),
        ),
        (
            "POST",
            "/repos/team/repo/labels",
            json_reply(json!({"id": 9, "name": "area/quay", "color": "ededed"})),
        ),
    ]);
    let repo = repo_on(&server, ForgeKind::GitHub, "team/repo");
    let account = agent_on(&server, "agent").remembering(Memory::default());
    let new = NewLabel::named("area/quay");
    repo.create_label(&account, &new).await.unwrap();
    repo.labels(&account).await.unwrap();
    let reads: Vec<_> = server
        .received()
        .into_iter()
        .filter(|received| received.line.starts_with("GET "))
        .map(|received| received.header("if-none-match").map(str::to_owned))
        .collect();
    assert_eq!(reads, [None, None]);
}

#[tokio::test]
async fn bitbucket_refuses_label_changes_without_asking() {
    let server = routed(Vec::new());
    let repo = repo_on(&server, ForgeKind::Bitbucket, "team/repo");
    let refused = repo
        .create_label(&agent_on(&server, "agent"), &NewLabel::named("bug"))
        .await;
    let message = format!("{:#}", refused.unwrap_err());
    assert!(message.contains("Bitbucket has no labels"), "{message}");
    assert!(server.received().is_empty());
}

fn named_repo(kind: ForgeKind, host: &str) -> ForgeRepo {
    let mut repo = ForgeRepo::host(host, "https", kind);
    repo.path = "team/repo".into();
    repo
}

#[test]
fn a_created_label_on_gitlab_takes_the_exclusivity_its_name_gives() {
    let repo = named_repo(ForgeKind::GitLab, "gitlab.com");
    let scoped = repo.created_label(&NewLabel::named("priority::high"));
    assert!(scoped.unwrap().exclusive);
    let plain = NewLabel {
        exclusive: Some(true),
        ..NewLabel::named("priority/high")
    };
    let refused = repo.created_label(&plain).unwrap_err();
    assert!(
        refused.downcast_ref::<Unsupported>().is_some(),
        "{refused:#}"
    );
}

#[test]
fn an_edited_label_keeps_what_the_edit_leaves_out() {
    let repo = named_repo(ForgeKind::Forgejo, "codeberg.org");
    let current = Label {
        exclusive: true,
        ..identified(1, "type/bug", "#d73a4a", "Something is broken").label
    };
    let edit = LabelEdit {
        name: Some("type/defect".into()),
        description: Some(String::new()),
        ..LabelEdit::default()
    };
    let edited = repo.edited_label(&current, &edit).unwrap();
    assert_eq!(
        edited,
        Label {
            name: "type/defect".into(),
            description: String::new(),
            ..current
        }
    );
}
