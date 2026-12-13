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

#[test]
fn newest_first_forges_show_the_parent_before_its_child() {
    let commit = |id: &str| PrCommit {
        id: id.into(),
        subject: String::new(),
        author: String::new(),
    };
    let parent = commit("9d0d81ee714d44171bbcf9d1c842eec2a26755a0");
    let child = commit("bdf462d73fdd5f4a936971841072b5e74b9e46a2");
    for forge in [ForgeKind::Forgejo, ForgeKind::GitLab, ForgeKind::Bitbucket] {
        let listed = listed(forge, vec![child.clone(), parent.clone()]);
        assert_eq!(listed.commits, [parent.clone(), child.clone()], "{forge}");
    }
    let github = listed(ForgeKind::GitHub, vec![parent.clone(), child.clone()]);
    assert_eq!(github.commits, [parent, child]);
}

#[test]
fn a_full_page_of_github_commits_names_its_limit() {
    let commit = PrCommit {
        id: ID.into(),
        subject: String::new(),
        author: String::new(),
    };
    let full = listed(ForgeKind::GitHub, vec![commit.clone(); 250]);
    assert_eq!(full.limit, Some(250));
    let fewer = listed(ForgeKind::GitHub, vec![commit; 249]);
    assert_eq!(fewer.limit, None);
}
