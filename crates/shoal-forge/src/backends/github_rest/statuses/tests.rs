use serde_json::json;
use shoal_forge_types::ci::commit_status::StatusState;

use super::*;

#[test]
fn a_status_posts_its_context_state_and_link_on_the_commit() -> anyhow::Result<()> {
    let repo = ForgeRepo::parse("https://github.com/team/project.git")?;
    let commit = CommitId::from("a".repeat(40));
    let status = CommitStatus {
        context: "shoal/review".into(),
        state: StatusState::Failure,
        description: "1/1 commit reviewed, 2 findings open".into(),
        target_url: Some("https://github.com/team/project/pull/3#review".into()),
    };
    let request = repo.kind().status_post(&repo, &commit, &status);
    assert_eq!(request.method, HttpMethod::Post);
    assert_eq!(
        request.endpoint,
        format!("repos/team/project/statuses/{commit}")
    );
    assert_eq!(
        request.body,
        Some(json!({
            "context": "shoal/review",
            "state": "failure",
            "description": "1/1 commit reviewed, 2 findings open",
            "target_url": "https://github.com/team/project/pull/3#review",
        }))
    );
    Ok(())
}
