use serde_json::json;

use super::{
    super::super::signed::{signed, tests::headers_of},
    *,
};
use crate::time::UnixTime;

fn claimed(id: &str, forge: &str, repository: &str, run: u64) -> ClaimedJob {
    ClaimedJob {
        id: id.into(),
        repository_id: "repo".into(),
        workspace_id: "space".into(),
        execution_id: None,
        launched_at: None,
        job: serde_json::from_value(json!({
            "job": {"handle": "h", "id": 1, "run": run, "name": "rust", "labels": []},
            "run": {"url": format!("https://{forge}/{repository}/actions/runs/9"),
                "commit": "abc", "trigger": "other"},
        }))
        .unwrap(),
        runner_id: None,
        taken: false,
    }
}

fn secret() -> Secret {
    serde_json::from_value(json!("server-secret")).unwrap()
}

/// A request of run `run` of `repository`, signed with `secret`.
fn request(repository: &str, run: &str, secret: &Secret) -> Signed {
    let headers = headers_of(repository, run, secret.expose().as_bytes(), "1", "");
    signed(&headers, UnixTime::from_seconds(2)).unwrap()
}

fn job_secret(claim: &str) -> Secret {
    secret().for_job(&claim.into())
}

#[test]
fn a_request_names_the_claim_of_its_run_in_its_repository() {
    let claims = [
        claimed("a", "forge.example", "team/repo", 41),
        claimed("b", "forge.example", "team/other", 42),
    ];
    let found = signed_claim(
        &claims,
        &request("team/other", "42", &job_secret("b")),
        &secret(),
    );
    assert_eq!(found.map(|claim| claim.id.as_str()), Some("b"));
    let another_run = request("team/repo", "42", &job_secret("b"));
    assert!(signed_claim(&claims, &another_run, &secret()).is_none());
    let another_repository = request("team/other", "41", &job_secret("a"));
    assert!(signed_claim(&claims, &another_repository, &secret()).is_none());
}

#[test]
fn a_request_names_the_claim_whose_secret_signed_it_when_two_forges_share_a_run() {
    let claims = [
        claimed("a", "a.example", "team/repo", 41),
        claimed("b", "b.example", "team/repo", 41),
    ];
    let found = signed_claim(
        &claims,
        &request("team/repo", "41", &job_secret("b")),
        &secret(),
    );
    assert_eq!(found.map(|claim| claim.id.as_str()), Some("b"));
    let server_signed = request("team/repo", "41", &secret());
    assert!(signed_claim(&claims, &server_signed, &secret()).is_none());
}
