use serde_json::json;

use super::*;

fn claimed(repository: &str, run: u64) -> ClaimedJob {
    ClaimedJob {
        id: "entry".into(),
        repository_id: "repo".into(),
        workspace_id: "space".into(),
        execution_id: None,
        launched_at: None,
        job: serde_json::from_value(json!({
            "job": {"handle": "h", "id": 1, "run": run, "name": "rust", "labels": []},
            "run": {"url": format!("https://forge.example/{repository}/actions/runs/9"),
                "commit": "abc", "trigger": "other"},
        }))
        .unwrap(),
        runner_id: None,
        taken: false,
    }
}

fn signer(repository: &str, run: &str) -> Signer {
    Signer {
        repository: repository.into(),
        run: run.into(),
        proxy: "http://127.0.0.1:1".into(),
        proxy_run: "p".into(),
    }
}

#[test]
fn a_request_names_the_claim_of_its_run_in_its_repository() {
    let claims = [claimed("team/repo", 41), claimed("team/other", 42)];
    let found = signed_claim(&claims, &signer("team/other", "42")).unwrap();
    assert_eq!(found.job.job.run.get(), 42);
    assert!(signed_claim(&claims, &signer("team/repo", "42")).is_none());
    assert!(signed_claim(&claims, &signer("team/other", "41")).is_none());
}
