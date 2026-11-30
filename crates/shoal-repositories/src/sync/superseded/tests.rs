use serde_json::{Value, json};
use shoal_core::test_support::{commit, git, repository};
use shoal_forge::test_support::Server;
use shoal_forge_types::backends::ForgeKind;
use shoal_protocol::model::{PulledBranch, SyncedRepository};

use crate::stand_in::Fixture;

/// A commit the checkout lacks, as one pushed after its last fetch.
const UNFETCHED: &str = "ffffffffffffffffffffffffffffffffffffffff";

/// A checkout with three commits on `main`, whose forge lists runs of two
/// workflows on them, and the runs the forge was asked to cancel once a sync
/// left `main` at its tip with `[ci] cancel_superseded` set to `cancel`.
async fn cancelled(cancel: bool) -> Vec<String> {
    let fixture = Fixture::new().await;
    let path = repository(fixture.root.path(), "repo");
    let head = || git(&path, &["rev-parse", "HEAD"]).trim().to_owned();
    let old = head();
    std::fs::write(path.join("tracked"), "mid").unwrap();
    commit(&path, "tracked");
    let mid = head();
    std::fs::write(path.join("tracked"), "tip").unwrap();
    commit(&path, "tracked");
    let tip = head();
    let runs = json!({"workflow_runs": [
        run(7, "ci.yml", UNFETCHED, "waiting"),
        run(6, "ci.yml", &tip, "running"),
        run(5, "docs.yml", &mid, "running"),
        run(4, "ci.yml", &mid, "waiting"),
        run(3, "ci.yml", &old, "running"),
        run(2, "ci.yml", &old, "success"),
    ]});
    let server = Server::start(move |request| {
        if (request.line).starts_with("GET /api/v1/repos/team/repo/actions/runs?") {
            return (200, Vec::new(), runs.to_string().into());
        }
        if request.line.starts_with("POST ") {
            return (204, Vec::new(), Vec::new());
        }
        (404, Vec::new(), Vec::new())
    });
    let host = &server.host;
    shoal_forge_types::hosts::learn(host, ForgeKind::Forgejo);
    fixture.configure(&format!(
        "[machine.forges.\"{host}\"]\ntype = \"forgejo\"\nuser_token = \"user\"\n\n\
         [ci]\ncancel_superseded = {cancel}\n"
    ));
    let origin = format!("http://{host}/team/repo");
    git(&path, &["remote", "add", "origin", &origin]);
    let repo = fixture.register(path.display()).await;
    let synced = SyncedRepository {
        repository_id: repo.id.clone(),
        remote: Some("origin".into()),
        default_branch: PulledBranch {
            branch: "main".into(),
            repository_id: repo.id.clone(),
            previous_commit: old.as_str().into(),
            commit: tip.as_str().into(),
            updated: true,
            skipped: None,
        },
    };
    fixture.repositories.cancel_superseded_runs(&synced).await;
    (server.received().into_iter())
        .map(|request| request.line)
        .filter(|line| line.starts_with("POST "))
        .collect()
}

/// A run of `workflow` on `commit` of `main` in `status`, as Forgejo lists
/// it.
fn run(id: u64, workflow: &str, commit: &str, status: &str) -> Value {
    json!({"id": id, "index_in_repo": id, "prettyref": "main", "workflow_id": workflow,
        "commit_sha": commit, "status": status})
}

#[tokio::test]
async fn a_new_tip_cancels_the_unfinished_older_runs_of_its_workflows() {
    // The docs workflow has no run on the tip, and the unfetched commit may
    // be newer than it.
    assert_eq!(
        cancelled(true).await,
        [
            "POST /api/v1/repos/team/repo/actions/runs/4/cancel",
            "POST /api/v1/repos/team/repo/actions/runs/3/cancel",
        ]
    );
}

#[tokio::test]
async fn a_new_tip_cancels_nothing_with_the_option_off() {
    assert!(cancelled(false).await.is_empty());
}
