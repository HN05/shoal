use super::*;
use crate::test_support::{Reply, Server, agent_on, repo_on};
use shoal_forge_types::items::{link::LinkKind, reference::ItemInput};

/// A diff whose bytes a careless read would change: a trailing space, a
/// CRLF line, a Latin-1 line that is no UTF-8, and a file without a final
/// newline.
const DIFF: &[u8] = b"diff --git a/a.txt b/a.txt\n\
index 1111111..2222222 100644\n\
--- a/a.txt\n\
+++ b/a.txt\n\
@@ -1,2 +1,2 @@\n\
-old \n\
+caf\xe9\r\n\
 kept\n\
\\ No newline at end of file\n";

fn diff_reply() -> Reply {
    (200, vec!["Content-Type: text/plain".into()], DIFF.to_vec())
}

/// PR 12's diff as `kind`'s forge, which `server` stands in for, serves
/// it.
async fn read(server: &Server, kind: ForgeKind) -> Result<Vec<u8>> {
    let repo = repo_on(server, kind, "team/repo");
    let pull = ItemRef::in_repository(&repo, LinkKind::Pr, &ItemInput::Number(12))?;
    repo.pull_diff(&agent_on(server, "token"), &pull).await
}

fn lines(server: &Server) -> Vec<String> {
    server
        .received()
        .into_iter()
        .map(|request| request.line)
        .collect()
}

#[tokio::test]
async fn forgejo_serves_the_diff_as_a_file_of_the_pr() -> Result<()> {
    let server = Server::start(|_| diff_reply());
    assert_eq!(read(&server, ForgeKind::Forgejo).await?, DIFF);
    assert_eq!(
        lines(&server),
        ["GET /api/v1/repos/team/repo/pulls/12.diff"]
    );
    Ok(())
}

#[tokio::test]
async fn github_serves_the_diff_for_the_pr_s_read_in_its_diff_media_type() -> Result<()> {
    let server = Server::start(|_| diff_reply());
    assert_eq!(read(&server, ForgeKind::GitHub).await?, DIFF);
    assert_eq!(lines(&server), ["GET /api/v3/repos/team/repo/pulls/12"]);
    let received = server.received();
    assert_eq!(
        received[0].header("accept"),
        Some("application/vnd.github.diff")
    );
    Ok(())
}

#[tokio::test]
async fn gitlab_serves_the_merge_request_s_raw_diffs() -> Result<()> {
    let server = Server::start(|_| diff_reply());
    assert_eq!(read(&server, ForgeKind::GitLab).await?, DIFF);
    assert_eq!(
        lines(&server),
        ["GET /api/v4/projects/team%2Frepo/merge_requests/12/raw_diffs"]
    );
    Ok(())
}

/// An instance without raw diffs answers 404, and its list of diffs gives
/// the files instead.
#[tokio::test]
async fn gitlab_without_raw_diffs_rebuilds_the_diff_from_its_list() -> Result<()> {
    let server = Server::start(|request| {
        if request.line.contains("/raw_diffs") {
            return (404, Vec::new(), br#"{"message":"404 Not found"}"#.to_vec());
        }
        let files = serde_json::json!([{
            "old_path": "a.txt", "new_path": "a.txt", "a_mode": "100644", "b_mode": "100644",
            "new_file": false, "renamed_file": false, "deleted_file": false,
            "diff": "@@ -1 +1 @@\n-old\n+new\n",
        }]);
        (200, Vec::new(), files.to_string().into())
    });
    let diff = String::from_utf8(read(&server, ForgeKind::GitLab).await?)?;
    assert_eq!(
        diff,
        "diff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ b/a.txt\n@@ -1 +1 @@\n-old\n+new\n"
    );
    let sent = lines(&server);
    assert!(
        sent[1].starts_with("GET /api/v4/projects/team%2Frepo/merge_requests/12/diffs?"),
        "{sent:?}"
    );
    Ok(())
}

#[tokio::test]
async fn a_pr_of_another_repository_is_refused_before_anything_is_sent() -> Result<()> {
    let server = Server::start(|_| diff_reply());
    let repo = repo_on(&server, ForgeKind::Forgejo, "team/repo");
    let other = repo_on(&server, ForgeKind::Forgejo, "team/other");
    let pull = ItemRef::in_repository(&other, LinkKind::Pr, &ItemInput::Number(12))?;
    let read = repo.pull_diff(&agent_on(&server, "token"), &pull).await;
    assert!(read.is_err(), "{read:?}");
    assert!(server.received().is_empty());
    Ok(())
}
