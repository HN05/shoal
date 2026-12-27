use serde_json::json;

use super::*;
use crate::test_support::{Server, agent_on, repo_on};
use shoal_forge_types::backends::ForgeKind;

fn lines(server: &Server) -> Vec<String> {
    server
        .received()
        .into_iter()
        .map(|request| request.line)
        .collect()
}

#[tokio::test]
async fn waiting_jobs_come_oldest_first_and_registration_round_trips() -> Result<()> {
    let server = Server::start(|request| {
        let body = match request.line.as_str() {
            "GET /api/v1/version" => json!({"version": "17.0.1+gitea-1.22.0"}),
            "GET /api/v1/repos/team/repo/actions/runners/jobs?labels=shoal" => json!([
                {"handle": "b", "id": 9, "run_id": 2, "name": "docs", "runs_on": ["shoal"], "status": "waiting"},
                {"handle": "a", "id": 4, "run_id": 1, "name": "rust", "runs_on": ["shoal"], "status": "waiting"},
            ]),
            "POST /api/v1/repos/team/repo/actions/runners" => {
                json!({"id": 5, "uuid": "u", "token": "t"})
            }
            "DELETE /api/v1/repos/team/repo/actions/runners/5" => {
                return (204, Vec::new(), Vec::new());
            }
            _ => return (404, Vec::new(), br#"{"message":"not found"}"#.to_vec()),
        };
        (200, Vec::new(), body.to_string().into())
    });
    let forgejo = repo_on(&server, ForgeKind::Forgejo, "team/repo");
    let account = agent_on(&server, "user");
    forgejo.require_runner(&account).await?;
    let jobs = forgejo.waiting_jobs(&account, &["shoal".into()]).await?;
    let handles: Vec<_> = jobs.iter().map(|job| job.handle.as_str()).collect();
    assert_eq!(handles, ["a", "b"]);
    let runner = forgejo.register_runner(&account, "shoal-host").await?;
    assert_eq!(runner.map(|runner| runner.uuid).as_deref(), Some("u"));
    forgejo.delete_runner(&account, RunnerId::new(5)).await?;
    forgejo.delete_runner(&account, RunnerId::new(6)).await?;
    assert_eq!(
        lines(&server).last().map(String::as_str),
        Some("DELETE /api/v1/repos/team/repo/actions/runners/6")
    );
    Ok(())
}

#[tokio::test]
async fn gitea_and_older_forgejo_run_no_jobs_and_other_forges_refuse_before_asking() -> Result<()> {
    let server = Server::start(|_| {
        let body = json!({"version": "1.22.0"});
        (200, Vec::new(), body.to_string().into())
    });
    let gitea = repo_on(&server, ForgeKind::Forgejo, "team/repo");
    let account = agent_on(&server, "user");
    assert!(gitea.require_runner(&account).await.is_err());

    let gitlab = repo_on(&server, ForgeKind::GitLab, "team/repo");
    let received = server.received().len();
    assert!(gitlab.runner_program().is_err());
    assert!(gitlab.waiting_jobs(&account, &[]).await.is_err());
    assert_eq!(server.received().len(), received);
    Ok(())
}

#[test]
fn runner_labels_compare_as_each_forge_matches_them() {
    let on = |kind| ForgeRepo::on(kind, "forge.example".into(), "team/repo", "https").unwrap();
    let github = on(ForgeKind::GitHub);
    assert_eq!(github.runner_label("Shoal"), github.runner_label("SHOAL"));
    let forgejo = on(ForgeKind::Forgejo);
    assert_ne!(forgejo.runner_label("Shoal"), forgejo.runner_label("SHOAL"));
}

#[test]
fn a_job_s_labels_are_the_set_its_forge_matches() {
    let on = |kind| ForgeRepo::on(kind, "forge.example".into(), "team/repo", "https").unwrap();
    let labels = |forge: &ForgeRepo, names: &[&str]| {
        forge.job_labels(
            &names
                .iter()
                .map(|name| (*name).to_owned())
                .collect::<Vec<_>>(),
        )
    };
    let github = on(ForgeKind::GitHub);
    assert_eq!(
        labels(&github, &["Shoal", "linux", "SHOAL"]),
        labels(&github, &["Linux", "shoal"])
    );
    let forgejo = on(ForgeKind::Forgejo);
    assert_ne!(labels(&forgejo, &["Shoal"]), labels(&forgejo, &["shoal"]));
    assert_eq!(
        labels(&forgejo, &["shoal", "linux", "shoal"]),
        labels(&forgejo, &["linux", "shoal"])
    );
}
