use serde_json::json;

use super::*;

#[test]
fn a_status_posts_under_its_name_in_gitlab_states() -> anyhow::Result<()> {
    let repo = ForgeRepo::parse("https://gitlab.com/group/sub/project.git")?;
    let commit = CommitId::from("b".repeat(40));
    let status = CommitStatus {
        context: "shoal/review".into(),
        state: StatusState::Pending,
        description: "0/2 commits reviewed, review running".into(),
        target_url: None,
    };
    let request = repo.kind().status_post(&repo, &commit, &status);
    assert_eq!(request.method, HttpMethod::Post);
    assert_eq!(
        request.endpoint,
        format!("projects/group%2Fsub%2Fproject/statuses/{commit}")
    );
    assert_eq!(
        request.body,
        Some(json!({
            "name": "shoal/review",
            "state": "running",
            "description": "0/2 commits reviewed, review running",
            "target_url": null,
        }))
    );
    let failed = CommitStatus {
        state: StatusState::Failure,
        ..status
    };
    let request = repo.kind().status_post(&repo, &commit, &failed);
    assert_eq!(
        request.body.as_ref().map(|body| &body["state"]),
        Some(&json!("failed"))
    );
    Ok(())
}
