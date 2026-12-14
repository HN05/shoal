use super::*;
use crate::{
    RepoRequests,
    test_support::{Server, agent_on, repo_on},
};
use serde_json::json;
use shoal_forge_types::backends::ForgeKind;

const ID: &str = "4083579493ce993013b9bfcee66789b25d020efb";

#[test]
fn pull_commits_use_the_git_author_and_first_message_line() -> Result<()> {
    let entries = [
        (
            ForgeKind::GitHub,
            json!({
                "sha": ID, "author": null,
                "commit": {"message": "Fix login\n\nBody", "author": {"name": "Jane Doe"}}
            }),
        ),
        (
            ForgeKind::Forgejo,
            json!({
                "sha": ID, "author": {"login": "jdoe"},
                "commit": {"message": "Fix login\r\nBody", "author": {"name": "Jane Doe"}}
            }),
        ),
        (
            ForgeKind::GitLab,
            json!({
                "id": ID, "title": "Fix login", "author_name": "Jane Doe"
            }),
        ),
        (
            ForgeKind::Bitbucket,
            json!({
                "hash": ID, "message": "Fix login\nBody",
                "author": {"raw": "Jane Doe <jane@example.org>"}
            }),
        ),
    ];
    for (forge, entry) in entries {
        assert_eq!(
            forge.pull_commit(&entry)?,
            PrCommit {
                id: ID.into(),
                subject: "Fix login".into(),
                author: "Jane Doe".into(),
            },
            "{forge}"
        );
    }
    Ok(())
}

#[tokio::test]
async fn merged_commits_refuse_a_missing_short_or_non_hex_id() {
    for entry in [
        json!({}),
        json!({"sha": "abc"}),
        json!({"sha": "g".repeat(40)}),
    ] {
        let server = Server::start(move |request| {
            let body = if request.line.contains("/commits?") {
                json!([{"sha": ID}, entry])
            } else {
                json!({"number": 7, "title": "Fix login", "state": "closed", "merged": true,
                    "base": {"ref": "main"}, "head": {"ref": "fix"}})
            };
            (200, Vec::new(), body.to_string().into())
        });
        let repo = repo_on(&server, ForgeKind::GitHub, "team/repo");
        let error = repo
            .merged_commits(&agent_on(&server, "token"), PullNumber::new(7))
            .await
            .unwrap_err();
        let message = format!("{error:#}");
        assert!(message.contains("full commit ID"), "{message}");
    }
}
