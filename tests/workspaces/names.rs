//! Workspace names: renaming a workspace, and the names and branches a new
//! one gets.
use super::forge::github_issue;
use super::recovery::{OWNER_MARKER, recovery_report, repaired_workspaces};
use super::*;

#[test]
fn workspace_rename_cli_infers_context_and_enforces_execution_scope() {
    let fixture = Fixture::new();
    let workspace = fixture.add("original");
    fixture.add("other");
    let path = Path::new(workspace["path"].as_str().unwrap());
    let binary = support::shoal_binary();
    let denied = fixture.run(&[
        "run",
        "--workspace",
        &fixture.id("original"),
        "--",
        binary,
        "--json",
        "branch",
        "rename",
        &fixture.id("other"),
        "stolen",
    ]);
    assert!(!denied.status.success());
    let error: Value = serde_json::from_slice(&denied.stderr).unwrap();
    assert_eq!(error["error"]["code"], "scope_denied", "{error}");
    assert_eq!(
        fixture.ok(&["status", &fixture.id("other")])["workspace"]["branch"],
        "other"
    );
    let renamed = fixture.ok(&[
        "run",
        "--workspace",
        &fixture.id("original"),
        "--",
        binary,
        "--json",
        "branch",
        "rename",
        "feature/topic",
    ]);
    assert_eq!(renamed["branch"], "feature/topic");
    assert_eq!(renamed["path"], workspace["path"]);
    let output = fixture
        .command()
        .current_dir(path)
        .args(["--json", "branch", "rename", "by-directory"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    // The workspace keeps its name through branch renames.
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap()["name"],
        "original"
    );
    let explicit = fixture.ok(&["branch", "rename", &fixture.id("original"), "explicit"]);
    assert_eq!(explicit["name"], "original");
    // JSON errors name the refusal, so programs need not read the message.
    for (args, code) in [
        (
            &[
                "--json",
                "branch",
                "rename",
                &fixture.id("original"),
                "other",
            ][..],
            "name_taken",
        ),
        // An ID no space has.
        (
            &["--json", "status", "0b9c3a52-6f4e-4d8a-9c1e-2f7b5d3a1e09"],
            "not_found",
        ),
    ] {
        let output = fixture.run(args);
        assert!(!output.status.success(), "{args:?}");
        let error: Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(error["error"]["code"], code, "{args:?}: {error}");
    }
    let db = shoal_store::test_support::open_database(fixture.root.path().join("state/state.db"))
        .unwrap();
    db.execute(
        "INSERT INTO executions(id,space_id,state) VALUES ('unknown',?1,'unknown')",
        [workspace["id"].as_str().unwrap()],
    )
    .unwrap();
    let denied = fixture.rename_branch("original", "blocked");
    assert_eq!(denied["type"], "error");
    assert_eq!(
        fixture.ok(&["status", &fixture.id("original")])["workspace"]["branch"],
        "explicit"
    );
    db.execute("DELETE FROM executions WHERE id='unknown'", [])
        .unwrap();
    let output = fixture.run(&[
        "run",
        "--workspace",
        &fixture.id("original"),
        "--",
        "/usr/bin/env",
    ]);
    assert!(output.status.success());
    // The workspace keeps the directory it was created in, after its
    // first branch.
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("SHOAL_WORKSPACE=original\n"),
        "{}",
        printed(&output)
    );
}

#[test]
fn workspace_rename_preserves_work_ownership_and_diff_bases() {
    let mut fixture =
        Fixture::with_config(Some("[resources.lock]\n[cleanup.done]\nenabled = false\n"));
    let workspace = fixture.add("original");
    let path = Path::new(workspace["path"].as_str().unwrap());
    let id = workspace["id"].as_str().unwrap();
    fixture.ok(&[
        "create",
        fixture.repo.to_str().unwrap(),
        "--branch",
        "dependent",
        "--base",
        "original",
    ]);
    fs::write(path.join("dirty"), "preserve\n").unwrap();
    git(path, &["config", "branch.original.remote", "."]);
    git(
        path,
        &["config", "branch.original.merge", "refs/heads/main"],
    );
    fixture.ok(&["acquire", "port", "web", "--space", &fixture.id("original")]);
    fixture.ok(&[
        "acquire",
        "resource",
        "lock",
        "--space",
        &fixture.id("original"),
    ]);
    // A PR registration names no branch, so it stays through the rename.
    fixture.acknowledge("original");
    fixture.ok(&["done", &fixture.id("original")]);
    let before = fixture.ok(&["status", &fixture.id("original")]);
    assert!(before["pr_cleanup"]["head"].is_string(), "{before}");
    let response = fixture.rename_branch("original", "feature/topic");
    assert_eq!(response["type"], "workspace", "{response}");
    let renamed = &response["data"];
    assert_eq!(renamed["name"], "original");
    assert_eq!(renamed["branch"], "feature/topic");
    assert_eq!(
        fixture.ok(&["status", &fixture.id("original")])["workspace"]["branch"],
        "feature/topic"
    );
    fs::write(path.join("after-rename"), "changed after rename\n").unwrap();
    git(path, &["add", "after-rename"]);
    let diff = fixture.run(&["diff", &fixture.id("original")]);
    assert!(diff.status.success());
    assert!(
        String::from_utf8_lossy(&diff.stdout).contains("changed after rename"),
        "{}",
        printed(&diff)
    );
    fixture.ok(&["done", "--undo", &fixture.id("original")]);
    fixture.ok(&["done", &fixture.id("original")]);
    for field in ["id", "path", "checkout"] {
        assert_eq!(renamed[field], workspace[field]);
    }
    assert_eq!(
        git(path, &["symbolic-ref", "HEAD"]).trim(),
        "refs/heads/feature/topic"
    );
    assert_eq!(
        git(path, &["rev-parse", "feature/topic@{upstream}"]),
        git(path, &["rev-parse", "main"])
    );
    let reflog = git(path, &["reflog", "show", "feature/topic"]);
    assert!(reflog.contains("renamed refs/heads/original"), "{reflog}");
    assert_eq!(
        fs::read_to_string(path.join("dirty")).unwrap(),
        "preserve\n"
    );
    assert_eq!(
        fixture.ok(&["status", &fixture.id("dependent")])["workspace"]["checkout"]["base"]["reference"],
        "refs/heads/feature/topic"
    );
    fixture.restart();
    let after = fixture.ok(&["status", id]);
    for field in ["ports", "resources"] {
        assert_eq!(after[field], before[field]);
    }
    assert_eq!(after["completion"]["head"], before["completion"]["head"]);
    assert_eq!(after["pr_cleanup"]["head"], before["pr_cleanup"]["head"]);
    assert_eq!(after["workspace"], *renamed);
}

#[test]
fn workspace_rename_issue_reopens_the_associated_workspace() {
    let fixture = Fixture::with_config(Some("[agents.pi]\ncommand = ['sh', '-c', 'exit 0']\n"));
    fixture.add_github_origin();
    fixture.script_github(&github_issue(34, "Fix API timeout", ""));
    let repo = fixture.repo.to_str().unwrap();
    let issue = [
        "start", "--wait", "34", "--repo", repo, "--here", "--agent", "pi",
    ];
    let created = fixture.ok(&[&issue[..], &["--base", "HEAD"]].concat());
    let renamed = fixture.ok(&[
        "branch",
        "rename",
        &fixture.id("Fix API timeout"),
        "renamed-issue",
    ]);
    let reopened = fixture.ok(&issue);
    assert_eq!(reopened["id"], created["id"]);
    assert_eq!(reopened["path"], created["path"]);
    assert_eq!(reopened["branch"], renamed["branch"]);
    assert_eq!(fixture.ok(&["list"]).as_array().unwrap().len(), 1);
}

#[test]
fn workspace_rename_refuses_taken_branches_and_recovers_git_failure() {
    let fixture = Fixture::new();
    let workspace = fixture.add("original");
    let path = Path::new(workspace["path"].as_str().unwrap());
    fixture.add("other-name");
    git(&fixture.repo, &["branch", "taken"]);
    for branch in [
        "taken",
        "bad name",
        "@{-1}",
        "HEAD",
        "@",
        "0123456789abcdef0123456789abcdef01234567",
        "taken/child",
    ] {
        let response = fixture.rename_branch("original", branch);
        assert_eq!(response["type"], "error", "{branch}: {response}");
        assert_eq!(
            fixture.ok(&["status", &fixture.id("original")])["workspace"],
            workspace
        );
        assert_eq!(
            git(path, &["symbolic-ref", "HEAD"]).trim(),
            "refs/heads/original"
        );
    }
    git(path, &["switch", "--detach"]);
    assert_eq!(
        fixture.rename_branch("original", "new-name")["type"],
        "error"
    );
    git(path, &["switch", "original"]);
    assert_eq!(
        fixture.rename_branch("original", "original")["type"],
        "workspace"
    );
    assert_eq!(
        fixture.rename_branch("original", "new-name")["type"],
        "workspace"
    );
    assert_eq!(
        fixture.rename_branch("original", "new/name")["type"],
        "workspace"
    );
    // A branch another workspace's directory is named after is fine too.
    assert_eq!(
        fixture.rename_branch("original", "other/name")["type"],
        "workspace"
    );
    fixture.ok(&["rm", "--wait", &fixture.id("original"), "--yes"]);
    assert!(!path.exists());
    assert!(
        git(
            &fixture.repo,
            &["for-each-ref", "--format=%(refname)", "refs/heads/new"]
        )
        .is_empty()
    );
    let reused = fixture.add("original");
    assert_eq!(reused["branch"], "original");
    assert_ne!(reused["id"], workspace["id"]);
}

#[test]
fn interrupted_workspace_rename_requires_explicit_repair() {
    for branch in ["original", "new/topic", "unrelated"] {
        let mut fixture = Fixture::with_config(Some("[resources.lock]\n"));
        let workspace = fixture.add("original");
        let path = Path::new(workspace["path"].as_str().unwrap());
        let id = workspace["id"].as_str().unwrap();
        fs::write(path.join("dirty"), "preserve\n").unwrap();
        let port = fixture.ok(&["acquire", "port", "web", "--space", &fixture.id("original")]);
        let lease = fixture.ok(&[
            "acquire",
            "resource",
            "lock",
            "--space",
            &fixture.id("original"),
        ]);
        let mut db =
            shoal_store::test_support::open_database(fixture.root.path().join("state/state.db"))
                .unwrap();
        db.execute(
            r#"INSERT INTO workspace_renames(workspace_id,kind,record)
                VALUES (?1,'rename','{"branch":"new/topic"}')"#,
            [id],
        )
        .unwrap();
        shoal_store::test_support::lifecycles::put_workspace_in(
            &mut db,
            id,
            shoal_protocol::state::WorkspaceState::Reconciling,
        )
        .unwrap();
        if branch != "original" {
            git(path, &["branch", "-m", branch]);
        }
        if branch == "new/topic" {
            fs::remove_file(
                Path::new(workspace["checkout"]["git_dir"].as_str().unwrap()).join(OWNER_MARKER),
            )
            .unwrap();
        }
        fixture.restart();
        assert_eq!(fixture.ok(&["status", id])["workspace"]["state"], "failed");
        if branch == "unrelated" {
            recovery_report(&fixture, &[id, "--repair"]);
            assert_eq!(
                db.query_row("SELECT COUNT(*) FROM workspace_renames", [], |row| row
                    .get::<_, i64>(0))
                    .unwrap(),
                1
            );
            git(path, &["branch", "-m", "original"]);
        }
        let repair_args = if branch == "new/topic" {
            vec![id, "--repair", "--reclaim"]
        } else {
            vec![id, "--repair"]
        };
        repaired_workspaces(&fixture, &repair_args);
        let inspection = fixture.ok(&["status", id]);
        assert_eq!(inspection["workspace"]["state"], "ready");
        assert_eq!(
            inspection["workspace"]["branch"],
            if branch == "new/topic" {
                "new/topic"
            } else {
                "original"
            }
        );
        assert_eq!(inspection["workspace"]["name"], "original");
        assert_eq!(inspection["workspace"]["path"], workspace["path"]);
        assert_eq!(inspection["ports"][0], port);
        assert_eq!(inspection["resources"][0], lease);
        assert_eq!(
            fs::read_to_string(path.join("dirty")).unwrap(),
            "preserve\n"
        );
        assert_eq!(
            db.query_row("SELECT COUNT(*) FROM workspace_renames", [], |row| row
                .get::<_, i64>(0))
                .unwrap(),
            0
        );
    }
}

#[test]
fn work_rename_finishes_an_interrupted_rename() {
    for (git_branch, requested) in [("original", "new/topic"), ("new/topic", "new/topic")] {
        let mut fixture = Fixture::new();
        let workspace = fixture.add("original");
        let path = Path::new(workspace["path"].as_str().unwrap());
        let id = workspace["id"].as_str().unwrap();
        let mut db =
            shoal_store::test_support::open_database(fixture.root.path().join("state/state.db"))
                .unwrap();
        db.execute(
            r#"INSERT INTO workspace_renames(workspace_id,kind,record)
                VALUES (?1,'rename','{"branch":"new/topic"}')"#,
            [id],
        )
        .unwrap();
        shoal_store::test_support::lifecycles::put_workspace_in(
            &mut db,
            id,
            shoal_protocol::state::WorkspaceState::Reconciling,
        )
        .unwrap();
        if git_branch != "original" {
            git(path, &["branch", "-m", git_branch]);
        }
        db.execute(
            "INSERT INTO executions(id,space_id,state) VALUES ('leftover',?1,'unknown')",
            [id],
        )
        .unwrap();
        fixture.restart();
        assert_eq!(fixture.ok(&["status", id])["workspace"]["state"], "failed");
        // Another recorded execution keeps the rename unfinished.
        let refused = fixture.run(&["branch", "rename", id, requested]);
        assert!(!refused.status.success());
        assert_eq!(fixture.ok(&["status", id])["workspace"]["state"], "failed");
        db.execute("DELETE FROM executions WHERE id='leftover'", [])
            .unwrap();
        // Running the rename again finishes or cancels the interrupted one,
        // then renames to the branch asked for.
        let renamed = fixture.ok(&["branch", "rename", id, requested]);
        assert_eq!(renamed["branch"], "new/topic");
        assert_eq!(renamed["state"], "ready");
        assert_eq!(
            db.query_row("SELECT COUNT(*) FROM workspace_renames", [], |row| row
                .get::<_, i64>(0))
                .unwrap(),
            0
        );
    }
}

#[test]
fn deleted_worktree_with_interrupted_rename_can_be_removed() {
    let fixture = Fixture::with_config(Some("[resources.lock]\n"));
    let workspace = fixture.add("original");
    // A commit of its own keeps the branch from the kept-branch sweep.
    commit_file(
        Path::new(workspace["path"].as_str().unwrap()),
        "original",
        "work",
    );
    fixture.ok(&["acquire", "port", "web", "--space", &fixture.id("original")]);
    fixture.ok(&[
        "acquire",
        "resource",
        "lock",
        "--space",
        &fixture.id("original"),
    ]);
    let id = workspace["id"].as_str().unwrap();
    let mut db =
        shoal_store::test_support::open_database(fixture.root.path().join("state/state.db"))
            .unwrap();
    db.execute(
        r#"INSERT INTO workspace_renames(workspace_id,kind,record)
                VALUES (?1,'rename','{"branch":"new/topic"}')"#,
        [id],
    )
    .unwrap();
    shoal_store::test_support::lifecycles::put_workspace_in(
        &mut db,
        id,
        shoal_protocol::state::WorkspaceState::Failed,
    )
    .unwrap();
    fs::remove_dir_all(workspace["path"].as_str().unwrap()).unwrap();
    drop(db);
    let removed = fixture.ok(&["rm", "--wait", &fixture.id("original")]);
    assert_eq!(removed["branch_deleted"], false);
    assert!(
        !fixture
            .run(&["status", &fixture.id("original")])
            .status
            .success()
    );
    assert!(
        fixture
            .ok(&["leases", "port", "--all"])
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert!(
        fixture
            .ok(&["leases", "resource", "--all"])
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert!(!git(&fixture.repo, &["rev-parse", "refs/heads/original"]).is_empty());
}

#[test]
fn concurrent_adds_take_their_own_branches_and_directories() {
    let fixture = Fixture::new();
    let start = |branch: &str| {
        fixture
            .command()
            .args(["create", fixture.repo.to_str().unwrap(), "--branch", branch])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    };
    // Branches whose directories would share a name: each workspace gets a
    // directory of its own and keeps the name it asked for.
    let starts = ["shared/topic", "shared-topic", "other/shared-topic"].map(start);
    for started in starts {
        assert!(started.wait_with_output().unwrap().status.success());
    }
    let listed = fixture.ok(&["list"]);
    let mut spaces: Vec<_> = (listed.as_array().unwrap().iter())
        .map(|workspace| {
            let path = Path::new(workspace["path"].as_str().unwrap());
            let directory = path.file_name().unwrap().to_str().unwrap().to_owned();
            (workspace["name"].as_str().unwrap().to_owned(), directory)
        })
        .collect();
    spaces.sort();
    let directories: std::collections::BTreeSet<_> = spaces
        .iter()
        .map(|(_, directory)| directory.clone())
        .collect();
    assert_eq!(directories.len(), 3, "{spaces:?}");
    let names: Vec<_> = spaces.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(
        names,
        ["other/shared-topic", "shared-topic", "shared/topic"]
    );
}

#[test]
fn branch_names_are_preserved_with_portable_directories() {
    let fixture = Fixture::new();
    // Branches Git accepts but a shell or path would not take literally;
    // the daemon's branch tests cover the names Git reads as revisions.
    for (branch, directory) in [
        ("release/v1.2", "release-v1-2"),
        ("feature/æøå-日本語", "feature--------"),
        ("refs/heads/topic", "refs-heads-topic"),
        ("topic/-leaf", "topic--leaf"),
        ("\u{2003}topic\u{2003}", "topic-"),
        (
            "topic/quote'\";$`(literal)&{ok}",
            "topic-quote------literal---ok-",
        ),
    ] {
        git(&fixture.repo, &["check-ref-format", "--branch", branch]);
        let workspace = fixture.add(branch);
        assert_eq!(workspace["branch"], branch);
        // The name is the branch as given, the directory a portable form.
        let name = shoal_protocol::space_names::SpaceName::derive(branch, "workspace");
        assert_eq!(workspace["name"], name.as_str(), "{branch}");
        let path = Path::new(workspace["path"].as_str().unwrap());
        assert_eq!(path.file_name().unwrap(), directory);
        assert_eq!(
            git(path, &["symbolic-ref", "HEAD"]),
            format!("refs/heads/{branch}\n")
        );
        let id = workspace["id"].as_str().unwrap();
        assert_eq!(fixture.ok(&["rm", "--wait", id])["branch_deleted"], true);
    }
}

#[test]
fn invalid_branch_names_fail_and_normalized_directories_take_suffixes() {
    let fixture = Fixture::new();
    git(&fixture.repo, &["switch", "-c", "previous"]);
    git(&fixture.repo, &["switch", "main"]);
    for branch in [
        "",
        "../escape",
        "/absolute",
        "trailing/",
        "double//slash",
        "bad..name",
        ".hidden",
        "x/.hidden",
        "bad.lock",
        "x/bad.lock/y",
        "bad.",
        "bad name",
        "bad\nname",
        "bad\\name",
        "bad~name",
        "bad^name",
        "bad:name",
        "bad?name",
        "bad*name",
        "bad[name",
        "-option",
        "@{1}",
        "@{-1}",
    ] {
        assert!(
            !fixture
                .run(&["create", fixture.repo.to_str().unwrap(), "--branch", branch])
                .status
                .success(),
            "{branch}"
        );
        assert_eq!(fixture.ok(&["list"]), serde_json::json!([]));
    }
    git(&fixture.repo, &["branch", "-d", "previous"]);
    // Branches whose directories would share a name each keep their own
    // name and take a free directory.
    for (branch, directory) in [
        ("feature/topic", "feature-topic"),
        ("feature-topic", "feature-topic-2"),
        ("feature.topic", "feature-topic-3"),
    ] {
        let workspace = fixture.add(branch);
        assert_eq!(workspace["name"], branch);
        let path = Path::new(workspace["path"].as_str().unwrap());
        assert_eq!(path.file_name().unwrap(), directory);
    }
}
