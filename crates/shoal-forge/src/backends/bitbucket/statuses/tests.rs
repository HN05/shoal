use serde_json::json;

use super::*;

#[test]
fn a_status_without_a_link_links_its_commit() -> anyhow::Result<()> {
    let repo = ForgeRepo::parse("https://bitbucket.org/team/project.git")?;
    let commit = CommitId::from("c".repeat(40));
    let status = CommitStatus {
        context: "shoal/review".into(),
        state: StatusState::Success,
        description: "3/3 commits reviewed".into(),
        target_url: None,
    };
    let request = repo.kind().status_post(&repo, &commit, &status);
    assert_eq!(request.method, HttpMethod::Post);
    assert_eq!(
        request.endpoint,
        format!("repositories/team/project/commit/{commit}/statuses/build")
    );
    assert_eq!(
        request.body,
        Some(json!({
            "key": "shoal/review",
            "name": "shoal/review",
            "state": "SUCCESSFUL",
            "description": "3/3 commits reviewed",
            "url": format!("https://bitbucket.org/team/project/commits/{commit}"),
        }))
    );
    Ok(())
}
