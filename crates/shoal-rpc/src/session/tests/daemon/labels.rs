use std::sync::{Arc, Mutex};

use super::*;

/// A Forgejo whose repository has the label `bug`, on no open issue or
/// PR, and creates and deletes the labels it is sent, with each request's
/// method and path recorded in `requests`.
async fn label_forge(fixture: &Fixture, settings: &str, requests: Requests) -> Server {
    let server = Server::start(move |request| {
        requests.lock().unwrap().push(request.line.clone());
        let (method, path) = request.line.split_once(' ').unwrap();
        let route = path.split('?').next().unwrap_or_default();
        let bug = json!({"id": 1, "name": "bug", "color": "ee0701", "description": "", "exclusive": false});
        let body = match (method, route) {
            (_, "/api/v1/user") => json!({"login": "shoal-user"}),
            ("GET", "/api/v1/repos/team/repo/labels") => json!([bug]),
            ("POST", "/api/v1/repos/team/repo/labels") => {
                let sent: Value = serde_json::from_str(&request.body).unwrap();
                json!({"id": 2, "name": sent["name"], "color": sent["color"], "description": "", "exclusive": false})
            }
            ("GET", "/api/v1/repos/team/repo/issues") => {
                return (200, vec!["X-Total-Count: 0".into()], b"[]".to_vec());
            }
            ("DELETE", "/api/v1/repos/team/repo/labels/1") => return (204, Vec::new(), Vec::new()),
            _ => return (404, Vec::new(), Vec::new()),
        };
        (200, Vec::new(), body.to_string().into())
    });
    serve_forge(fixture, server, settings).await
}

type Requests = Arc<Mutex<Vec<String>>>;

#[tokio::test]
async fn a_created_label_comes_back_and_the_repositorys_labels_list() {
    let fixture = Fixture::start().await;
    let _forge = label_forge(&fixture, "", Requests::default()).await;
    let mut user = fixture.client(fixture.user()).await;

    let create = json!({"name": "type/test", "space": fixture.space()});
    let created = user.result("shoal/labels/create", create).await;
    let listed = user
        .result("shoal/labels/list", json!({"space": fixture.space()}))
        .await;

    conforms(&created, "shoal/labels/create");
    assert_eq!(created["name"], "type/test", "{created}");
    conforms(&listed, "shoal/labels/list");
    assert_eq!(listed[0]["name"], "bug", "{listed}");
}

#[tokio::test]
async fn a_planned_deletion_deletes_the_label_once_its_plan_comes_back() {
    let fixture = Fixture::start().await;
    let requests = Requests::default();
    let _forge = label_forge(&fixture, "", requests.clone()).await;
    let mut user = fixture.client(fixture.user()).await;

    let plan = json!({"name": "bug", "space": fixture.space()});
    let planned = user.result("shoal/labels/plan_deletion", plan).await;
    let confirm = json!({"plan": planned["plan"], "space": fixture.space()});
    let deleted = user.result("shoal/labels/delete", confirm).await;

    conforms(&planned, "shoal/labels/plan_deletion");
    conforms(&deleted, "shoal/labels/delete");
    assert_eq!(
        deleted["plan"]["label"]["label"]["name"], "bug",
        "{deleted}"
    );
    let sent = requests.lock().unwrap().clone();
    let deletes = sent
        .iter()
        .filter(|line| line.starts_with("DELETE "))
        .count();
    assert_eq!(deletes, 1, "{sent:?}");
}

#[tokio::test]
async fn an_agents_label_waits_for_approval_where_labels_are_proposed() {
    let fixture = Fixture::start().await;
    let proposed = "[permissions]\nlabels = \"propose\"\n";
    let _forge = label_forge(&fixture, proposed, Requests::default()).await;
    let local = Local {
        in_own_space: true,
        ..Local::default()
    };
    let mut agent = Client::connect_with(fixture.agent(&fixture.workspace).await, local);
    agent.initialize().await;

    let asked = agent
        .call("shoal/labels/create", json!({"name": "type/test"}))
        .await;

    assert_eq!(
        error_code(&asked),
        (codes::SHOAL_FAILURE, Some("approval_pending")),
        "{asked}"
    );
}
