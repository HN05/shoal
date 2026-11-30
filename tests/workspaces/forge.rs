//! The forge: reviews, linked items and their watches, PR cleanup,
//! restacking and `shoal view`.
use super::chats::start_test_chat;
use super::*;
use support::forge::github_search;

/// GitHub's answers listing `issues` and `pulls` as team/project's open
/// items, each PR from its `topic` branch.
pub(crate) fn github_open_items(
    issues: &[(u64, &str)],
    pulls: &[(u64, &str)],
) -> serde_json::Map<String, Value> {
    let items = |items: &[(u64, &str)]| -> Vec<Value> {
        items
            .iter()
            .map(|(number, title)| {
                serde_json::json!({"number": number, "title": title, "state": "open", "labels": []})
            })
            .collect()
    };
    let mut responses = serde_json::Map::new();
    responses.insert(
        github_search("repo:team/project is:issue is:open", 1),
        serde_json::json!({"body": {"items": items(issues)}}),
    );
    responses.insert(
        github_search("repo:team/project is:pr is:open", 1),
        serde_json::json!({"body": {"items": items(pulls)}}),
    );
    for (number, title) in pulls {
        responses.insert(
            format!("GET repos/team/project/pulls/{number}"),
            serde_json::json!({"body": {"number": number, "title": title, "state": "open",
                "body": "", "labels": [], "draft": false,
                "head": {"ref": "topic", "sha": "head", "repo": {"full_name": "team/project"}},
                "base": {"ref": "main"}}}),
        );
    }
    responses
}

/// The REST answers for open issue `number` of GitHub's team/project,
/// titled `title` and described by `body`, which no issue blocks and
/// nobody commented on.
pub(crate) fn github_issue(number: u64, title: &str, body: &str) -> serde_json::Map<String, Value> {
    let issue = format!("repos/team/project/issues/{number}");
    let responses = serde_json::json!({
        format!("GET {issue}"): {"body": {"number": number, "title": title, "state": "open",
            "body": body, "labels": [], "comments": 0}},
        format!("GET {issue}/comments?per_page=100&page=1"): {"body": []},
        format!("GET {issue}/dependencies/blocked_by?per_page=100&page=1"): {"body": []},
    });
    responses.as_object().unwrap().clone()
}

/// The REST answers for open PR `number` of `branch` on GitHub's
/// team/project and its activity, which has none.
fn github_pr(number: u64, branch: &str) -> serde_json::Map<String, Value> {
    let pull = format!("repos/team/project/pulls/{number}");
    let commit = "repos/team/project/commits/head";
    let responses = serde_json::json!({
        format!("GET {pull}"): {"body": {"number": number, "title": "PR", "state": "open",
            "body": "", "labels": [], "draft": false, "mergeable": true,
            "head": {"ref": branch, "sha": "head", "repo": {"full_name": "team/project"}},
            "base": {"ref": "main", "sha": "base"}}},
        format!("GET repos/team/project/issues/{number}/comments?per_page=100&page=1"): {"body": []},
        format!("GET {pull}/reviews?per_page=100&page=1"): {"body": []},
        format!("GET {pull}/comments?per_page=100&page=1"): {"body": []},
        format!("GET {commit}/check-runs?filter=latest&per_page=100"):
            {"body": {"total_count": 0, "check_runs": []}},
        format!("GET {commit}/status?per_page=100"): {"body": {"total_count": 0, "statuses": []}},
    });
    responses.as_object().unwrap().clone()
}

/// A start on a PR whose head branch a workspace that cannot reopen has,
/// as one whose setup failed, is refused before a picker asks for its
/// agent.
#[test]
fn a_prs_start_refuses_a_head_workspace_that_cannot_reopen_before_prompting() {
    let fixture = Fixture::new();
    fixture.add_github_origin();
    fixture.script_github(&github_pr(7, "topic"));
    let repo = fixture.repo.to_str().unwrap();
    commit_resource_config(&fixture.repo, "git_profile = 'missing'\n");
    let failed = fixture.run(&["create", repo, "--branch", "topic"]);
    assert!(!failed.status.success(), "{}", printed(&failed));
    let link = "https://github.com/team/project/pull/7";
    let args = ["start", link, "--mode", "worker"];
    fixture.assert_refused_before_prompting(&args, "is failed");
}

/// The answer listing `runs` as the check runs on the head commit of a
/// [`github_pr`].
fn github_check_runs(runs: Value) -> (String, Value) {
    let count = runs.as_array().unwrap().len();
    (
        "GET repos/team/project/commits/head/check-runs?filter=latest&per_page=100".into(),
        serde_json::json!({"body": {"total_count": count, "check_runs": runs}}),
    )
}

#[test]
fn review_runs_the_configured_command_or_queues_an_agent_review() {
    let fixture = Fixture::with_config(Some(
        "agent.default = 'reviewer'\n[commands]\nreview = ['printf', 'manual %s', '{branch}']\n[agents.reviewer]\ncommand = ['printf', '%s|', '{prompt}', '{args}']\n[agents.absent]\ncommand = ['no-such-reviewer']\nreview = ['{prompt}']\n",
    ));
    fixture.add("changes");
    assert!(
        !fixture
            .run(&["review", "run", &fixture.id("changes")])
            .status
            .success()
    );
    assert_eq!(
        fixture
            .run(&["review", "run", &fixture.id("changes"), "--manual"])
            .stdout,
        b"manual changes"
    );
    for args in [
        &[
            "review",
            "run",
            &fixture.id("changes"),
            "--agent",
            "reviewer",
            "--",
            "extra",
        ][..],
        &[
            "review",
            "run",
            &fixture.id("changes"),
            "--agent",
            "reviewer",
        ],
        &["review", "run", &fixture.id("changes"), "--agent", "absent"],
    ] {
        let output = fixture.run(args);
        assert!(!output.status.success(), "{}", printed(&output));
    }
    // Nothing was queued.
    assert_eq!(
        fixture.ok(&["review", "ls", &fixture.id("changes")]),
        serde_json::json!([])
    );
    // Without a configured review command, the agent reviews in the daemon,
    // writing its review with Shoal's commands.
    let fixture = Fixture::with_config(Some(REVIEWER_CONFIG));
    install_reviewer(&fixture, WRITES_A_NIT);
    fixture.add("agent-only");
    // The daemon may start it before replying, so its state is not checked.
    let queued = fixture.ok(&["review", "run", &fixture.id("agent-only")]);
    let id = queued["id"].to_string();
    let review = fixture.ok(&["watch", "review", &id]);
    assert_eq!(review["state"], "finished", "{review}");
    assert_eq!(review["reviewer"], "reviewer");
    // The finding is a thread the workspace holds, which resolves it.
    let thread = &review["threads"][0];
    assert_eq!(thread["kind"], "review", "{review}");
    assert_eq!(thread["finding"]["severity"], "nit", "{review}");
    let number = thread["number"].as_str().unwrap();
    let resolved = fixture.ok(&[
        "thread",
        "resolve",
        number,
        "false-positive",
        "--reason",
        "The name says it",
    ]);
    assert_eq!(
        resolved["resolution"]["outcome"], "false-positive",
        "{resolved}"
    );
    let listed = fixture.ok(&["review", "ls", &fixture.id("agent-only")]);
    assert_eq!(listed[0]["id"].to_string(), id);
    assert_eq!(fixture.ok(&["view", "review", &id])["summary"], "One nit.");
    let workspaces = fixture.ok(&["list"]);
    assert_eq!(workspaces[0]["latest_review"]["status"], "finished: 1 nit");
    // Plain view shows it in a repository without a forge, with nothing linked.
    let viewed = fixture.ok(&["view", "--space", &fixture.id("agent-only")]);
    assert_eq!(viewed, serde_json::json!([viewed[0]]), "{viewed}");
    assert_eq!(viewed[0]["kind"], "review", "{viewed}");
    assert_eq!(viewed[0]["id"].to_string(), id);
}

/// The config of a reviewer agent, `reviewer-agent` on the fixture's path,
/// which [`install_reviewer`] installs.
const REVIEWER_CONFIG: &str = "agent.default = 'reviewer'\n[agents.reviewer]\n\
    command = ['reviewer-agent']\nreview = ['{prompt}']\n";

/// A reviewer that writes a review of one nit with the real `shoal`.
const WRITES_A_NIT: &str = r#"#!/bin/sh
'{shoal}' thread open 'Name it' --code tracked:1-1 --severity nit --body 'Say what it holds.' > /dev/null || exit 1
'{shoal}' review submit --body 'One nit.' > /dev/null
"#;

/// Install `script` as the reviewer of [`REVIEWER_CONFIG`], with `{shoal}`
/// naming the `shoal` binary and `{dir}` the fixture's root.
fn install_reviewer(fixture: &Fixture, script: &str) {
    let script = (script.replace("{shoal}", support::shoal_binary()))
        .replace("{dir}", fixture.root.path().to_str().unwrap());
    install_test_script(fixture.root.path().join("bin/reviewer-agent"), script);
}

/// A reviewer whose run exits without submitting leaves no findings and
/// fails its review, and its scope refuses what is not its review.
#[test]
fn a_reviewer_that_does_not_submit_fails_and_leaves_no_findings() {
    let fixture = Fixture::with_config(Some(REVIEWER_CONFIG));
    install_reviewer(
        &fixture,
        r#"#!/bin/sh
'{shoal}' thread open 'Name it' --code tracked:1-1 --severity nit > /dev/null || exit 1
'{shoal}' thread open 'Which name?' --kind question > /dev/null 2> '{dir}/question.err'
echo $? > '{dir}/question.code'
"#,
    );
    fixture.add("unsubmitted");
    let id = fixture.ok(&["review", "run", &fixture.id("unsubmitted")])["id"].to_string();
    let review = fixture.ok(&["watch", "review", &id]);
    assert_eq!(review["state"], "failed", "{review}");
    assert_eq!(review["failure"], "not-submitted", "{review}");
    // It opened one, which went with its run.
    assert!(review.get("threads").is_none(), "{review}");
    let threads = fixture.ok(&[
        "thread",
        "list",
        "--space",
        &fixture.id("unsubmitted"),
        "--state",
        "all",
    ]);
    assert!(
        threads["threads"].as_array().is_none_or(Vec::is_empty),
        "{threads}"
    );
    let code = fs::read_to_string(fixture.root.path().join("question.code")).unwrap();
    assert_ne!(code.trim(), "0");
    let refused = fs::read_to_string(fixture.root.path().join("question.err")).unwrap();
    assert!(refused.contains("a review run only reads"), "{refused}");
}

#[test]
fn a_review_watch_outlasts_a_daemon_restart() {
    // The reviewer waits for the gate, for at most a minute, then approves.
    let mut fixture = Fixture::with_config(Some(REVIEWER_CONFIG));
    install_reviewer(
        &fixture,
        r#"#!/bin/sh
i=0; while [ ! -e '{dir}/gate' ] && [ $i -lt 600 ]; do sleep 0.1; i=$((i+1)); done
'{shoal}' review submit --approve --body 'No issues found.' > /dev/null
"#,
    );
    let gate = fixture.root.path().join("gate");
    fixture.add("watched");
    let id = fixture.ok(&["review", "run", &fixture.id("watched")])["id"].to_string();
    wait_until("the review to run", || {
        fixture.ok(&["view", "review", &id])["state"] == "running"
    });
    let mut watch = fixture
        .command()
        .args(["--json", "watch", "review", &id])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // The restart stops the reviewer; the review starts over and the watch
    // waits on.
    fixture.restart();
    fs::write(&gate, "").unwrap();
    if try_wait_for(|| watch.try_wait().unwrap()).is_none() {
        let _ = watch.kill();
    }
    let output = watch.wait_with_output().unwrap();
    assert!(output.status.success(), "{}", printed(&output));
    let review: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(review["state"], "finished", "{review}");
}

/// An upstream remote served at ssh://git@forge.example/team/project.git;
/// returns the author's clone.
pub(crate) fn forge_origin(fixture: &Fixture) -> PathBuf {
    let author = upstream_remote(fixture);
    let remote = fixture.root.path().join("origin.git");
    let ssh = fixture.root.path().join("ssh");
    install_test_script(
        &ssh,
        format!(
            "#!/bin/sh\nfor last; do :; done\nexec sh -c \"$(printf '%s' \"$last\" | sed 's|/team/project.git|{}|')\"\n",
            remote.display()
        ),
    );
    git(
        &fixture.repo,
        &["config", "core.sshCommand", ssh.to_str().unwrap()],
    );
    git(
        &fixture.repo,
        &[
            "remote",
            "set-url",
            "origin",
            "ssh://git@forge.example/team/project.git",
        ],
    );
    author
}

#[test]
fn review_refers_issues_to_plan_mode() {
    let fixture = Fixture::with_config(Some(
        "agent.default = 'reviewer'\n[agents.reviewer]\ncommand = ['printf', '%s', '{prompt}']\n",
    ));
    forge_origin(&fixture);
    let output = fixture
        .command()
        .args([
            "review",
            "run",
            "https://forge.example/team/project/issues/12",
        ])
        .current_dir(&fixture.repo)
        .output()
        .unwrap();
    assert!(!output.status.success());
    let output = fixture
        .command()
        .args(["review", "run", "--issue", "12"])
        .current_dir(&fixture.repo)
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert_eq!(fixture.ok(&["list"]), serde_json::json!([]));
}

#[test]
fn a_chat_reviews_its_linked_pr_and_lists_and_cancels_that_review() {
    let fixture = Fixture::with_config(Some(
        "agent.default = 'reviewer'\n[agents.reviewer]\ncommand = ['sh']\nreview = ['-c', 'exit 1', '{prompt}']\n",
    ));
    let author = forge_origin(&fixture);
    git(&author, &["switch", "-c", "fix"]);
    fs::write(author.join("fix"), "change\n").unwrap();
    git(&author, &["add", "fix"]);
    git_with_identity(&author, &["commit", "-m", "fix"]);
    git(&author, &["push", "origin", "fix"]);
    let bin = fixture.root.path().join("bin");
    install_api_curl(&bin);
    let mut pull = forgejo_pull(7, "open", "fix", &"7".repeat(40));
    pull["head"]["repo"]["full_name"] = "team/project".into();
    script_api(fixture.root.path(), "repos/team/project/pulls/7", &pull);
    let path = format!(
        "{}:{}",
        bin.display(),
        support::runner_path().to_string_lossy()
    );
    let (mut agent, _) = start_test_chat(&fixture, "planning");
    let run = |args: &[&str]| {
        fixture
            .command()
            .arg("--json")
            .args(args)
            .current_dir(&fixture.repo)
            .env("PATH", &path)
            .output()
            .unwrap()
    };
    // Nothing linked: nothing to review.
    let output = run(&[
        "review",
        "run",
        &fixture.id("planning"),
        "--agent",
        "reviewer",
    ]);
    assert!(!output.status.success(), "{}", printed(&output));
    let output = run(&[
        "link",
        "pr",
        "7",
        "assigned",
        "--space",
        &fixture.id("planning"),
    ]);
    assert!(output.status.success(), "{}", printed(&output));
    // The linked PR is reviewed in the workspace that owns its head, and
    // posting applies to it.
    let output = run(&["review", "run", &fixture.id("planning"), "--no-post"]);
    assert!(output.status.success(), "{}", printed(&output));
    let ended = fixture.ok(&["watch", "review", "1"]);
    let url = "https://forge.example/team/project/pulls/7";
    assert_eq!(ended["target"]["url"], url, "{ended}");
    assert_eq!(ended["target"]["post"], false, "{ended}");
    let listed = fixture.ok(&["review", "ls", &fixture.id("planning")]);
    assert_eq!(listed[0]["id"], 1, "{listed}");
    let output = run(&["review", "cancel", "--space", &fixture.id("planning")]);
    assert!(!output.status.success(), "{}", printed(&output));
    agent.kill().unwrap();
    agent.wait().unwrap();
}

#[test]
fn review_opens_a_pr_head_against_its_base_and_reuses_the_owner() {
    let fixture = Fixture::with_config(Some(
        "agent.default = 'reviewer'\n[agents.reviewer]\ncommand = ['sh']\nreview = ['-c', 'exit 1', '{prompt}']\n",
    ));
    let author = forge_origin(&fixture);
    let commit = |message: &str| {
        fs::write(author.join(message), "change\n").unwrap();
        git(&author, &["add", message]);
        git_with_identity(&author, &["commit", "-m", message]);
    };
    git(&author, &["switch", "-c", "stack/base"]);
    commit("base");
    git(&author, &["switch", "-c", "stack/top"]);
    commit("top");
    git(&author, &["push", "origin", "stack/base", "stack/top"]);

    // The daemon also queries the PR when linking it, through the fixture's bin.
    let bin = fixture.root.path().join("bin");
    install_api_curl(&bin);
    let mut pull = forgejo_pull(7, "open", "stack/top", &"7".repeat(40));
    pull["title"] = "Top change".into();
    pull["base"]["ref"] = "stack/base".into();
    pull["head"]["repo"]["full_name"] = "team/project".into();
    script_api(fixture.root.path(), "repos/team/project/pulls/7", &pull);
    let path = format!(
        "{}:{}",
        bin.display(),
        support::runner_path().to_string_lossy()
    );
    let review = |target: &[&str]| {
        fixture
            .command()
            .args(["review", "run"])
            .args(target)
            .args(["--agent", "reviewer"])
            .current_dir(&fixture.repo)
            .env("PATH", &path)
            .output()
            .unwrap()
    };
    let output = review(&["--pr", "7"]);
    assert!(output.status.success(), "{}", printed(&output));
    // The review covers the PR's head against its base, both from origin.
    let ended = fixture.ok(&["watch", "review", "1"]);
    assert_eq!(ended["target"]["head"], "stack/top", "{ended}");
    assert_eq!(ended["target"]["base"], "stack/base", "{ended}");
    assert_eq!(
        ended["head"],
        git(&author, &["rev-parse", "stack/top"]).trim()
    );
    assert_eq!(ended["failure"], "execution-failed");
    let urls = fs::read_to_string(fixture.root.path().join("curl-urls")).unwrap();
    assert!(
        urls.contains("https://forge.example/api/v1/repos/team/project/pulls/7\n"),
        "{urls}"
    );
    let url = "https://forge.example/team/project/pulls/7";
    let linked_prs =
        || fixture.ok(&["status", &fixture.id("Top change")])["workspace"]["links"]["prs"].clone();
    let pr = serde_json::json!({"kind": "pr", "url": url, "title": "Top change"});
    assert_eq!(linked_prs(), serde_json::json!([pr]));
    // Opening the PR again relinks it to its owner.
    fixture.ok(&[
        "unlink",
        "pr",
        url,
        "assigned",
        "--space",
        &fixture.id("Top change"),
    ]);
    assert_eq!(linked_prs(), serde_json::json!([]));
    let added = fixture
        .command()
        .args([
            "--json",
            "create",
            "https://forge.example/team/project/pulls/7",
        ])
        .env("PATH", &path)
        .output()
        .unwrap();
    assert!(added.status.success(), "{}", printed(&added));
    assert_eq!(linked_prs(), serde_json::json!([pr]));
    let added: Value = serde_json::from_slice(&added.stdout).unwrap();
    assert_eq!(added["branch"], "stack/top");
    assert_eq!(added["links"]["prs"], serde_json::json!([pr]));
    let branch = fixture.ok(&[
        "create",
        "https://forge.example/team/project/src/branch/stack%2Ftop",
    ]);
    assert_eq!(branch["id"], added["id"]);
    let workspace = &fixture.ok(&["status", &fixture.id("Top change")])["workspace"];
    assert_eq!(
        workspace["checkout"]["base"]["reference"],
        "refs/remotes/origin/stack/base"
    );
    let path_in = Path::new(workspace["path"].as_str().unwrap());
    assert_eq!(
        git(
            path_in,
            &["merge-base", "--fork-point", "origin/stack/base", "HEAD"]
        ),
        git(&author, &["rev-parse", "stack/base"])
    );

    // Reviewing in the owner links the PR as well.
    fixture.ok(&[
        "unlink",
        "pr",
        url,
        "assigned",
        "--space",
        &fixture.id("Top change"),
    ]);
    commit("more");
    git(&author, &["push", "origin", "stack/top"]);
    let output = review(&["https://forge.example/team/project/pulls/7", "--no-post"]);
    assert!(output.status.success(), "{}", printed(&output));
    assert_eq!(linked_prs(), serde_json::json!([pr]));
    assert_eq!(
        fixture.ok(&["watch", "review", "2"])["target"]["post"],
        false
    );
    assert!(path_in.join("more").exists());
    // A diverged workspace is left for the reviewer to reconcile.
    git(path_in, &["reset", "--hard", "HEAD~1"]);
    fs::write(path_in.join("local"), "change\n").unwrap();
    git(path_in, &["add", "local"]);
    git_with_identity(path_in, &["commit", "-m", "local"]);
    assert!(!review(&["--pr", "7"]).status.success());
    let output = review(&["https://forge.example/other/project/pulls/7"]);
    assert!(!output.status.success());
}

#[test]
fn link_picks_an_omitted_open_issue_or_pull_request() {
    let fixture = Fixture::new();
    fixture.add("topic");
    fixture.add_github_origin();
    let mut responses = github_open_items(&[(34, "Fix API timeout")], &[(7, "Topic")]);
    responses.extend(github_issue(34, "Fix API timeout", ""));
    fixture.script_github(&responses);
    let missing = fixture.run(&["link", "assigned", "--space", &fixture.id("topic")]);
    assert!(!missing.status.success());
    let picker = fixture.root.path().join("bin/fzf");
    for (args, kind, number) in [
        (
            vec!["link", "assigned", "--space", &fixture.id("topic")],
            "Pull request",
            "7",
        ),
        (
            vec!["link", "issue", "assigned", "--space", &fixture.id("topic")],
            "",
            "34",
        ),
    ] {
        install_test_script(
            &picker,
            format!("#!/bin/sh\nawk -F '\\t' '$2 == \"{kind}\" || $1 == \"{number}\" {{print}}'\n"),
        );
        let (output, transcript) = fixture.interactive_command(fixture.command().args(&args), "");
        assert!(output.status.success(), "{} {transcript}", printed(&output));
    }
    let workspace = fixture.ok(&["status", &fixture.id("topic")]);
    assert_eq!(
        workspace["workspace"]["links"]["prs"],
        serde_json::json!([{"kind": "pr", "url": "https://github.com/team/project/pull/7",
            "title": "Topic"}])
    );
    assert_eq!(
        workspace["workspace"]["links"]["issues"][0]["url"],
        "https://github.com/team/project/issues/34"
    );
    assert_eq!(
        workspace["workspace"]["links"]["issues"][0]["title"],
        "Fix API timeout"
    );
}

/// A `curl` for `bin` that answers GitHub and Forgejo API requests from
/// files that [`script_api`] writes, logging each URL to `$HOME/curl-urls`.
pub(crate) fn install_api_curl(bin: &Path) {
    install_test_script(
        bin.join("curl"),
        r#"#!/bin/sh
cat >/dev/null
for arg; do url=$arg; done
printf '%s\n' "$url" >> "$HOME/curl-urls"
case "$url" in
  https://api.github.com/*) path=${url#https://api.github.com/};;
  *) path=${url#*/api/v1/};;
esac
key=$(printf %s "$path" | tr '/?&=' '____')
if [ -f "$HOME/api/$key" ]; then
  cat "$HOME/api/$key"
  printf '\n0 200'
else
  printf '{"message":"no fixture for %s"}\n0 404' "$key"
fi
"#,
    );
}

/// Answer `GET <endpoint>` under a forge's API root with `body` through the
/// fake curl.
pub(crate) fn script_api(home: &Path, endpoint: &str, body: &Value) {
    let key: String = endpoint
        .chars()
        .map(|c| if "/?&=".contains(c) { '_' } else { c })
        .collect();
    fs::create_dir_all(home.join("api")).unwrap();
    fs::write(home.join("api").join(key), body.to_string()).unwrap();
}

/// A Forgejo PR of `team/repo` from its `head` branch at commit `sha`.
pub(crate) fn forgejo_pull(number: u64, state: &str, head: &str, sha: &str) -> Value {
    let merged = state == "merged";
    serde_json::json!({"number": number, "title": format!("PR {number}"),
        "state": if merged { "closed" } else { state }, "merged": merged, "body": "", "labels": [],
        "head": {"ref": head, "sha": sha, "repo": {"full_name": "team/repo"}},
        "base": {"ref": "main"}, "mergeable": true})
}

pub(crate) fn wait_removed(fixture: &Fixture, name: &str) {
    try_wait_for(|| {
        (!fixture
            .ok(&["list"])
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w["name"] == name))
        .then_some(())
    })
    .unwrap_or_else(|| {
        panic!(
            "PR cleanup did not remove workspace: {}",
            fixture.ok(&["status", &fixture.id(name)])
        )
    });
}

fn wait_pr_error(fixture: &Fixture, name: &str, message: &str) {
    let mut inspection = Value::Null;
    try_wait_for(|| {
        inspection = fixture.ok(&["status", &fixture.id(name)]);
        inspection["pr_cleanup"]["error"]
            .as_str()
            .is_some_and(|s| s.contains(message))
            .then_some(())
    })
    .unwrap_or_else(|| panic!("expected {message}: {inspection}"));
}

#[test]
fn merged_stops_agent_and_releases_resources_without_idle_delay() {
    let fixture = Fixture::with_config(Some("[cleanup.auto]\nenabled=false\n[resources.device]\n"));
    let workspace = fixture.add("merged");
    fixture.ok(&["acquire", "port", "web", "--space", &fixture.id("merged")]);
    fixture.ok(&[
        "acquire",
        "resource",
        "device",
        "--space",
        &fixture.id("merged"),
    ]);
    let mut wrapper = fixture
        .command()
        .args(["run", "--workspace", &fixture.id("merged"), "--"])
        .args(READABLE_SLEEP)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    wait_registered_execution(&fixture, "merged");
    assert_eq!(fixture.acknowledge("merged")["type"], "ok");
    wait_removed(&fixture, "merged");
    assert!(!wrapper.wait().unwrap().success());
    assert!(!Path::new(workspace["path"].as_str().unwrap()).exists());
    assert!(
        fixture
            .ok(&["leases", "resource", "--all"])
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert!(
        fixture
            .ok(&["leases", "port", "--all"])
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn merged_retains_dirty_work_and_changed_head_across_restart_and_can_be_cancelled() {
    let mut fixture = Fixture::new();
    let workspace = fixture.add("retain");
    let path = Path::new(workspace["path"].as_str().unwrap());
    fs::write(path.join("dirty"), "keep").unwrap();
    assert_eq!(fixture.acknowledge("retain")["type"], "ok");
    wait_pr_error(&fixture, "retain", "uncommitted");
    git(path, &["add", "dirty"]);
    git_with_identity(path, &["commit", "-m", "new work"]);
    fixture.restart();
    wait_pr_error(&fixture, "retain", "HEAD changed");
    assert!(path.join("dirty").exists());
    fixture.ok(&["unlink", "pr", "assigned", "--space", &fixture.id("retain")]);
    assert!(fixture.ok(&["status", &fixture.id("retain")])["pr_cleanup"].is_null());
}

#[test]
fn pr_cleanup_can_be_disabled_independently() {
    let fixture = Fixture::with_config(Some("[cleanup.pr]\nenabled=false\n"));
    fixture.add("keep");
    // Linking does not depend on PR cleanup.
    fixture.add_github_origin();
    fixture.script_github(&github_pr(7, "keep"));
    fixture.ok(&[
        "link",
        "pr",
        "7",
        "assigned",
        "--space",
        &fixture.id("keep"),
    ]);
    assert_eq!(
        fixture.ok(&["status", &fixture.id("keep")])["workspace"]["links"]["prs"],
        serde_json::json!([{"kind": "pr", "url": "https://github.com/team/project/pull/7",
            "title": "PR"}])
    );
    fixture.ok(&["unlink", "pr", "assigned", "--space", &fixture.id("keep")]);
    let output = fixture.acknowledge("keep");
    assert_eq!(output["type"], "error");
    assert!(fixture.ok(&["status", &fixture.id("keep")])["pr_cleanup"].is_null());
}

#[test]
fn persisted_pr_registrations_survive_disabled_cleanup_and_clear_after_restart() {
    let mut fixture = Fixture::with_config(Some(
        "[cleanup.pr]\nenabled=false\n[cleanup.auto]\nenabled=false\n",
    ));
    for name in ["watch", "acknowledged"] {
        let workspace = fixture.add(name);
        let head = git(
            Path::new(workspace["path"].as_str().unwrap()),
            &["rev-parse", "HEAD"],
        );
        let record = if name == "watch" {
            serde_json::json!({"urls": ["https://forge.example/team/repo/pulls/7"], "head": null, "error": "previous lookup failure"})
        } else {
            serde_json::json!({"head": head.trim(), "error": null})
        };
        let db =
            shoal_store::test_support::open_database(fixture.root.path().join("state/state.db"))
                .unwrap();
        db.execute(
            "INSERT INTO pr_cleanup(space_id,record) VALUES (?1,?2)",
            rusqlite::params![workspace["id"].as_str().unwrap(), record.to_string()],
        )
        .unwrap();
        fixture.restart();
        assert_eq!(
            fixture.ok(&["status", &fixture.id(name)])["pr_cleanup"],
            record
        );
        assert_eq!(fixture.acknowledge(name)["type"], "error");
        assert_eq!(
            fixture.ok(&["status", &fixture.id(name)])["pr_cleanup"],
            record
        );
        // Clear remains allowed while disabled, including for a scoped caller.
        assert_eq!(
            fixture.ok(&[
                "run",
                "--workspace",
                &fixture.id(name),
                "--",
                support::shoal_binary(),
                "--json",
                "unlink",
                "pr",
                "assigned",
            ]),
            serde_json::json!({"registered": false})
        );
        fixture.restart();
        assert!(fixture.ok(&["status", &fixture.id(name)])["pr_cleanup"].is_null());
        let again = fixture.run(&["unlink", "pr", "assigned", "--space", &fixture.id(name)]);
        assert!(!again.status.success(), "{}", printed(&again));
        assert!(Path::new(workspace["path"].as_str().unwrap()).exists());
    }
}

#[test]
fn invalid_persisted_pr_registration_retains_workspace_and_can_be_cleared() {
    let mut fixture = Fixture::with_config(Some("[cleanup.auto]\nenabled=false\n"));
    let workspace = fixture.add("invalid");
    let db = shoal_store::test_support::open_database(fixture.root.path().join("state/state.db"))
        .unwrap();
    for record in [
        serde_json::json!({"head": null, "error": null}),
        serde_json::json!({"urls": ["https://forge.example/team/repo/pulls/7"], "head": "abc123", "error": null}),
    ] {
        db.execute(
            "INSERT INTO pr_cleanup(space_id,record) VALUES (?1,?2)",
            rusqlite::params![workspace["id"].as_str().unwrap(), record.to_string()],
        )
        .unwrap();
        fixture.restart();
        let output = fixture.run(&["status", &fixture.id("invalid")]);
        assert!(!output.status.success());
        assert!(Path::new(workspace["path"].as_str().unwrap()).exists());
        fixture.ok(&[
            "unlink",
            "pr",
            "assigned",
            "--space",
            &fixture.id("invalid"),
        ]);
        assert!(fixture.ok(&["status", &fixture.id("invalid")])["pr_cleanup"].is_null());
    }
}

#[test]
fn repository_config_sets_pr_cleanup_over_the_global_default() {
    let fixture = Fixture::with_config(Some("[cleanup.pr]\nenabled=false\n"));
    fs::write(
        fixture.repo.join(".shoal.toml"),
        "[cleanup.pr]\nenabled=true\n",
    )
    .unwrap();
    git(&fixture.repo, &["add", ".shoal.toml"]);
    git_with_identity(&fixture.repo, &["commit", "-q", "-m", "enable pr cleanup"]);
    fixture.add("merged");
    assert_eq!(fixture.acknowledge("merged")["type"], "ok");
    wait_removed(&fixture, "merged");
    // The saved config is the top layer.
    let saved = fixture.root.path().join("saved.toml");
    fs::write(&saved, "[cleanup.pr]\nenabled=false\n").unwrap();
    fixture.save_local_config(fixture.repo.to_str().unwrap(), &saved);
    fixture.add("kept");
    let output = fixture.acknowledge("kept");
    assert_eq!(output["type"], "error");
    assert!(fixture.ok(&["status", &fixture.id("kept")])["pr_cleanup"].is_null());
}

#[test]
fn pr_watch_checks_github_state_and_commit_and_survives_restart() {
    let mut fixture = Fixture::with_config(Some("[cleanup.auto]\nenabled=false\n"));
    let workspace = fixture.add("watch");
    let failed = fixture.run(&[
        "link",
        "pr",
        "56",
        "assigned",
        "--space",
        &fixture.id("watch"),
    ]);
    assert!(!failed.status.success());
    assert!(fixture.ok(&["status", &fixture.id("watch")])["pr_cleanup"].is_null());
    git(
        &fixture.repo,
        &[
            "remote",
            "add",
            "origin",
            "https://github.com/team/repo.git",
        ],
    );
    let failed = fixture.run(&[
        "link",
        "pr",
        "https://github.com/team/repo/pull/56",
        "assigned",
        "--space",
        &fixture.id("watch"),
    ]);
    assert!(!failed.status.success());
    assert!(fixture.ok(&["status", &fixture.id("watch")])["pr_cleanup"].is_null());
    assert!(
        !fixture
            .run(&[
                "link",
                "pr",
                "https://github.com/other/repo/pull/56",
                "assigned",
                "--space",
                &fixture.id("watch")
            ])
            .status
            .success()
    );
    let write_response = |fixture: &Fixture, state: &str, head: &str| {
        let pull = "repos/team/repo/pulls/56";
        let responses = serde_json::json!({
            format!("GET {pull}"): {"body": {"number": 56, "title": "Watch",
                "state": if state == "open" { "open" } else { "closed" },
                "merged": state == "merged", "labels": [],
                "head": {"ref": "watch"}, "base": {"ref": "main"}}},
            format!("GET {pull}/commits?per_page=100&page=1"): {"body": [{"sha": head}]},
        });
        fixture.script_github(responses.as_object().unwrap());
    };
    let head = git(
        Path::new(workspace["path"].as_str().unwrap()),
        &["rev-parse", "HEAD"],
    )
    .trim()
    .to_owned();
    write_response(&fixture, "open", &head);
    fixture.ok(&[
        "link",
        "pr",
        "https://github.com/team/repo/pull/56",
        "assigned",
        "--space",
        &fixture.id("watch"),
    ]);
    fixture.ok(&["unlink", "pr", "assigned", "--space", &fixture.id("watch")]);
    let events = fixture
        .command()
        .args(["--json", "internal", "events"])
        .output()
        .unwrap();
    assert!(events.status.success());
    let events: Vec<Value> = String::from_utf8(events.stdout)
        .unwrap()
        .lines()
        .map(serde_json::from_str)
        .collect::<Result<_, _>>()
        .unwrap();
    for kind in ["linked", "unlinked"] {
        let event = events
            .iter()
            .find(|event| event["kind"] == kind)
            .unwrap_or_else(|| panic!("missing {kind} event"));
        assert_eq!(event["link"]["kind"], "pr");
        assert_eq!(event["link"]["relation"], "assigned");
        assert_eq!(event["link"]["url"], "https://github.com/team/repo/pull/56");
    }
    fixture.ok(&[
        "link",
        "pr",
        "56",
        "assigned",
        "--space",
        &fixture.id("watch"),
    ]);
    fixture.ok(&["unlink", "pr", "assigned", "--space", &fixture.id("watch")]);
    // Scoped callers can omit the workspace and register by number too.
    fixture.ok(&[
        "run",
        "--workspace",
        &fixture.id("watch"),
        "--",
        support::shoal_binary(),
        "--json",
        "link",
        "pr",
        "56",
        "assigned",
    ]);
    fixture.restart();
    assert_eq!(
        fixture.ok(&["status", &fixture.id("watch")])["pr_cleanup"]["urls"][0],
        "https://github.com/team/repo/pull/56"
    );
    // Watched PRs are looked up once the assignment is done.
    fixture.ok(&["done", &fixture.id("watch")]);
    // A persisted number must not silently follow a changed origin.
    git(
        &fixture.repo,
        &[
            "remote",
            "set-url",
            "origin",
            "https://github.com/other/repo.git",
        ],
    );
    fixture.restart();
    wait_pr_error(&fixture, "watch", "different repository");
    git(
        &fixture.repo,
        &[
            "remote",
            "set-url",
            "origin",
            "https://github.com/team/repo.git",
        ],
    );
    write_response(&fixture, "merged", &"a".repeat(40));
    // Checking the default branch for HEAD's changes must not reach GitHub.
    git(&fixture.repo, &["config", "protocol.https.allow", "never"]);
    fixture.restart();
    wait_pr_error(&fixture, "watch", "do not contain HEAD");
    let malformed =
        serde_json::json!({"GET repos/team/repo/pulls/56": {"body": "malformed output"}});
    fixture.script_github(malformed.as_object().unwrap());
    fixture.restart();
    wait_pr_error(&fixture, "watch", "expected");
    write_response(&fixture, "closed", &head);
    fixture.restart();
    assert!(Path::new(workspace["path"].as_str().unwrap()).exists());
    write_response(&fixture, "merged", &head);
    fixture.restart();
    wait_removed(&fixture, "watch");
}

#[test]
fn pr_watch_checks_forgejo_merge_and_commits_through_the_api() {
    let fixture = Fixture::new();
    let workspace = fixture.add("forgejo-watch");
    git(
        &fixture.repo,
        &[
            "remote",
            "add",
            "origin",
            "https://forge.example/team/repo.git",
        ],
    );
    let home = fixture.root.path();
    install_api_curl(&home.join("bin"));
    let head = git(
        Path::new(workspace["path"].as_str().unwrap()),
        &["rev-parse", "HEAD"],
    );
    let head = head.trim();
    script_api(
        home,
        "repos/team/repo/pulls/56",
        &forgejo_pull(56, "merged", "forgejo-watch", head),
    );
    script_api(
        home,
        "repos/team/repo/pulls/56/commits?limit=50&page=1",
        &serde_json::json!([{"sha": head}]),
    );
    fixture.ok(&[
        "link",
        "pr",
        "56",
        "assigned",
        "--space",
        &fixture.id("forgejo-watch"),
    ]);
    // A merge alone waits for the agent's explicit done.
    assert!(fixture.ok(&["status", &fixture.id("forgejo-watch")])["completion"].is_null());
    fixture.ok(&["done", &fixture.id("forgejo-watch")]);
    wait_removed(&fixture, "forgejo-watch");
}

#[test]
fn pr_wait_wakes_for_failed_ci_reviews_and_conflicts_with_own_scope() {
    let mut fixture = Fixture::with_config(Some("[cleanup.auto]\nenabled=false\n"));
    let workspace = fixture.add("watch");
    fixture.add("other");
    fixture.add_github_origin();
    let mut responses = github_pr(7, "watch");
    let mut checks = serde_json::json!([
        {"name":"rust","status":"in_progress","conclusion":null,"details_url":"rust/1"},
        {"name":"review","status":"completed","conclusion":"success","details_url":"review/1"}
    ]);
    let (runs, answer) = github_check_runs(checks.clone());
    responses.insert(runs, answer);
    // Linked before its finding, which its watch then reports.
    fixture.script_github(&responses);
    fixture.ok(&[
        "link",
        "pr",
        "7",
        "assigned",
        "--space",
        &fixture.id("watch"),
    ]);
    responses.insert(
        "GET repos/team/project/pulls/7/comments?per_page=100&page=1".into(),
        serde_json::json!({"body": [{"id":1,"body":"review finding","user":{"login":"bot"}}]}),
    );
    fixture.script_github(&responses);
    let binary = support::shoal_binary();
    let first = fixture.ok(&[
        "run",
        "--workspace",
        &fixture.id("watch"),
        "--",
        binary,
        "--json",
        "watch",
        "pr",
    ]);
    assert_eq!(first["timed_out"], false);
    let kinds: Vec<_> = first["updates"]
        .as_array()
        .unwrap()
        .iter()
        .map(|update| update["kind"].as_str().unwrap())
        .collect();
    // The passing check waits for the one still running.
    assert_eq!(kinds, ["comment"]);
    assert_eq!(
        first["updates"][0]["message"],
        "1 new inline comment from bot; read them with shoal view https://github.com/team/project/pull/7"
    );
    assert_eq!(
        first["updates"][0]["url"],
        "https://github.com/team/project/pull/7"
    );
    let denied = fixture.run(&[
        "run",
        "--workspace",
        &fixture.id("watch"),
        "--",
        binary,
        &fixture.id("watch"),
        "pr",
        "--space",
        &fixture.id("other"),
    ]);
    assert!(!denied.status.success());
    fixture.restart();
    // Completion being disabled does not disable activity waits.
    let path = Path::new(workspace["path"].as_str().unwrap());
    fs::write(path.join(".shoal.toml"), "[cleanup.pr]\nenabled=false\n").unwrap();
    checks[0]["status"] = serde_json::json!("completed");
    checks[0]["conclusion"] = serde_json::json!("failure");
    let (runs, answer) = github_check_runs(checks);
    responses.insert(runs, answer);
    responses["GET repos/team/project/pulls/7"]["body"]["mergeable"] = serde_json::json!(false);
    fixture.script_github(&responses);
    let result = fixture
        .command()
        .current_dir(path)
        .args(["--json", "watch", "pr"])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let second: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(second["updates"].as_array().unwrap().len(), 2);
    assert_eq!(second["updates"][0]["message"], "review: success");
    // The check has no Actions job; tests/forge.rs covers the log it adds.
    assert_eq!(second["updates"][1]["message"], "rust: failure");
    // A conflict is reported once a second poll sees it at the same commits.
    let third = fixture.ok(&["watch", "pr", "--space", &fixture.id("watch")]);
    assert_eq!(third["updates"].as_array().unwrap().len(), 1, "{third}");
    assert_eq!(third["updates"][0]["kind"], "merge_conflict");
    assert!(fixture.ok(&["status", &fixture.id("watch")])["completion"].is_null());
    fixture.ok(&["unlink", "pr", "assigned", "--space", &fixture.id("watch")]);
    let missing = fixture.run(&["watch", "pr", "--space", &fixture.id("watch")]);
    assert!(!missing.status.success());
}

#[test]
fn a_newer_pr_wait_supersedes_the_older_one_without_taking_its_updates() {
    let fixture = Fixture::with_config(Some("[cleanup.auto]\nenabled=false\n"));
    fixture.add("waits");
    fixture.add_github_origin();
    let mut responses = github_pr(7, "waits");
    // Linked before its comment, which its watch then reports.
    fixture.script_github(&responses);
    // Lookups after linking block until released, so the first wait is still polling when
    // the second starts.
    install_test_script(
        fixture.root.path().join("bin/curl"),
        r#"#!/bin/sh
if [ -f "$HOME/block" ]; then
  touch "$HOME/polled"
  while test ! -f "$HOME/release"; do sleep 0.02; done
fi
exec "$HOME/forge.py" "$@"
"#,
    );
    fixture.ok(&[
        "link",
        "pr",
        "7",
        "assigned",
        "--space",
        &fixture.id("waits"),
    ]);
    responses.insert(
        "GET repos/team/project/issues/7/comments?per_page=100&page=1".into(),
        serde_json::json!({"body": [{"id":1,"node_id":"IC_1","body":"review"}]}),
    );
    fixture.script_github(&responses);
    fs::write(fixture.root.path().join("block"), "").unwrap();
    let wait = || {
        fixture
            .command()
            .args(["--json", "watch", "pr", "--space", &fixture.id("waits")])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    };
    let mut older = wait();
    let polled = fixture.root.path().join("polled");
    wait_until("the first wait's lookup", || polled.exists());
    let newer = wait();
    wait_until("the superseded wait", || {
        older.try_wait().unwrap().is_some()
    });
    let output = older.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let superseded: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(superseded["superseded"], true);
    assert!(superseded["updates"].as_array().unwrap().is_empty());
    fs::write(fixture.root.path().join("release"), "").unwrap();
    let output = newer.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let received: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(received["superseded"], false);
    assert_eq!(received["updates"][0]["kind"], "comment");
}

#[test]
fn unified_items_link_filter_and_watch_explicit_targets_without_completion() {
    let mut fixture = Fixture::with_config(Some("[cleanup.auto]\nenabled=false\n"));
    fixture.add("items");
    fixture.add("other");
    fixture.add_github_origin();
    // Issue `number` with one comment, and PR 7 with another; neither has
    // one without `body`.
    let write_issue = |fixture: &Fixture, number: u64, body: Option<&str>| {
        let mut responses = github_pr(7, "items");
        let comments = |number: u64| {
            format!("GET repos/team/project/issues/{number}/comments?per_page=100&page=1")
        };
        let issue = serde_json::json!({
            format!("GET repos/team/project/issues/{number}"): {"body": {"number": number,
                "title": "Issue", "state": "open", "body": "", "labels": [],
                "pull_request": null}},
            comments(number): {"body": body.map_or(serde_json::json!([]), |body| {
                serde_json::json!([{"id": 1, "node_id": "IC_1", "body": body}])
            })},
            comments(7): {"body": body.map_or(serde_json::json!([]), |_| {
                serde_json::json!([{"id": 2, "node_id": "IC_2", "body": "PR comment"}])
            })},
        });
        responses.extend(issue.as_object().unwrap().clone());
        fixture.script_github(&responses);
    };
    // Linked before their comments, which their watches then report.
    write_issue(&fixture, 1, None);
    fixture.ok(&[
        "link",
        "pr",
        "7",
        "assigned",
        "--space",
        &fixture.id("items"),
    ]);
    fixture.ok(&[
        "link",
        "https://github.com/team/project/issues/1",
        "assigned",
        "--space",
        &fixture.id("items"),
    ]);
    write_issue(&fixture, 1, Some("first"));
    let binary = support::shoal_binary();
    let filtered = fixture.ok(&[
        "run",
        "--workspace",
        &fixture.id("items"),
        "--",
        binary,
        "--json",
        "watch",
        "pr",
    ]);
    assert_eq!(filtered["updates"].as_array().unwrap().len(), 1);
    assert_eq!(
        filtered["updates"][0]["url"],
        "https://github.com/team/project/pull/7"
    );
    let issue = fixture.ok(&["watch", "issue", "--space", &fixture.id("items")]);
    assert_eq!(
        issue["updates"][0]["url"],
        "https://github.com/team/project/issues/1"
    );
    write_issue(&fixture, 1, Some("changed"));
    let all = fixture.ok(&["watch", "--space", &fixture.id("items")]);
    assert_eq!(all["updates"].as_array().unwrap().len(), 1);
    fixture.restart();
    write_issue(&fixture, 1, Some("changed after restart"));
    let direct = fixture.ok(&[
        "watch",
        "https://github.com/team/project/issues/1",
        "--space",
        &fixture.id("items"),
    ]);
    assert_eq!(direct["updates"].as_array().unwrap().len(), 1);
    assert!(
        !fixture
            .run(&[
                "unlink",
                "issue",
                "2",
                "assigned",
                "--space",
                &fixture.id("items")
            ])
            .status
            .success()
    );
    assert!(
        !fixture
            .run(&[
                "run",
                "--workspace",
                &fixture.id("items"),
                "--",
                binary,
                &fixture.id("watch"),
                "--workspace",
                &fixture.id("other")
            ])
            .status
            .success()
    );
    fixture.ok(&[
        "run",
        "--workspace",
        &fixture.id("items"),
        "--",
        binary,
        "--json",
        "unlink",
        "issue",
        "1",
        "assigned",
    ]);
    let inspection = fixture.ok(&["status", &fixture.id("items")]);
    assert_eq!(inspection["issues"], serde_json::json!([]));
    assert_eq!(
        inspection["pr_cleanup"]["urls"][0],
        "https://github.com/team/project/pull/7"
    );
    write_issue(&fixture, 2, Some("unlinked issue"));
    let explicit = fixture.ok(&["watch", "issue", "2", "--space", &fixture.id("items")]);
    assert_eq!(
        explicit["updates"][0]["url"],
        "https://github.com/team/project/issues/2"
    );
    let inspection = fixture.ok(&["status", &fixture.id("items")]);
    assert_eq!(inspection["issues"], serde_json::json!([]));
    assert!(inspection["completion"].is_null());
    write_issue(&fixture, 1, Some("relink"));
    fixture.ok(&[
        "link",
        "issue",
        "1",
        "assigned",
        "--space",
        &fixture.id("items"),
    ]);
    fixture.ok(&["unlink", "assigned", "--space", &fixture.id("items")]);
    assert_eq!(
        fixture.ok(&["status", &fixture.id("items")])["issues"],
        serde_json::json!([])
    );
    assert!(fixture.ok(&["status", &fixture.id("items")])["pr_cleanup"].is_null());
    // With nothing linked, a watch waits for branch conflicts alone.
    let items = PathBuf::from(
        fixture.ok(&["status", &fixture.id("items")])["workspace"]["path"]
            .as_str()
            .unwrap(),
    );
    commit_file(&items, "conflict", "workspace\n");
    commit_file(&fixture.repo, "conflict", "main\n");
    let branch = fixture.ok(&["watch", "--space", &fixture.id("items")]);
    assert_eq!(branch["updates"][0]["kind"], "merge_conflict");
    assert_eq!(branch["updates"][0]["url"], "items");
    assert_eq!(
        branch["updates"][0]["message"],
        "Conflicts with main: conflict"
    );
    let mut fork = github_pr(7, "fork-topic");
    fork["GET repos/team/project/pulls/7"]["body"]["head"]["repo"]["full_name"] =
        serde_json::json!("fork/project");
    fork.insert(
        "GET repos/team/project/issues/7/comments?per_page=100&page=1".into(),
        serde_json::json!({"body": [{"id": 2, "node_id": "IC_2", "body": "PR comment"}]}),
    );
    fixture.script_github(&fork);
    let explicit = fixture.ok(&["watch", "pr", "7", "--space", &fixture.id("items")]);
    assert_eq!(explicit["updates"].as_array().unwrap().len(), 1);
    assert!(fixture.ok(&["status", &fixture.id("items")])["pr_cleanup"].is_null());
    assert!(
        !fixture
            .run(&[
                "watch",
                "https://github.com/other/project/issues/2",
                "--space",
                &fixture.id("items")
            ])
            .status
            .success()
    );
}

#[test]
fn watch_explicit_forgejo_fork_pr_without_linking_or_checkout() {
    let fixture = Fixture::with_config(Some("[cleanup.auto]\nenabled=false\n"));
    fixture.add("items");
    git(
        &fixture.repo,
        &[
            "remote",
            "add",
            "origin",
            "https://forge.example/team/repo.git",
        ],
    );
    let home = fixture.root.path();
    install_api_curl(&home.join("bin"));
    let sha = "a".repeat(40);
    let mut pull = forgejo_pull(7, "open", "fork-topic", &sha);
    pull["head"]["repo"]["full_name"] = "other/repo".into();
    script_api(home, "repos/team/repo/pulls/7", &pull);
    script_api(
        home,
        "repos/team/repo/issues/7/comments?limit=50&page=1",
        &serde_json::json!([{"id": 1, "body": "please test forks"}]),
    );
    script_api(
        home,
        "repos/team/repo/pulls/7/reviews?limit=50&page=1",
        &serde_json::json!([]),
    );
    script_api(
        home,
        &format!("repos/team/repo/commits/{sha}/status?limit=50"),
        &serde_json::json!({"total_count": 1, "statuses": [{"context": "rust", "status": "success"}]}),
    );
    let watched = fixture.ok(&["watch", "pr", "7", "--space", &fixture.id("items")]);
    let updates = watched["updates"].as_array().unwrap();
    assert_eq!(updates.len(), 2);
    assert_eq!(updates[0]["kind"], "comment");
    assert_eq!(updates[1]["message"], "rust: success");
    assert_eq!(updates[0]["url"], "https://forge.example/team/repo/pulls/7");
    let inspection = fixture.ok(&["status", &fixture.id("items")]);
    assert!(inspection["pr_cleanup"].is_null());
    assert!(inspection["completion"].is_null());
    assert_eq!(inspection["workspace"]["branch"], "items");
}

#[test]
fn watch_forgejo_issue_reports_comments_closure_and_reopening() {
    let fixture = Fixture::with_config(Some("[cleanup.auto]\nenabled=false\n"));
    fixture.add("issue-watch");
    git(
        &fixture.repo,
        &[
            "remote",
            "add",
            "origin",
            "https://forge.example/team/repo.git",
        ],
    );
    // The unfiltered watch checks branch conflicts against the default branch.
    git(
        &fixture.repo,
        &[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/main",
        ],
    );
    let home = fixture.root.path();
    install_api_curl(&home.join("bin"));
    let state = |state: &str| {
        script_api(
            home,
            "repos/team/repo/issues/8",
            &serde_json::json!({"number": 8, "title": "Issue", "state": state, "body": "",
                "labels": [], "pull_request": null}),
        )
    };
    state("open");
    let comments = |comments: serde_json::Value| {
        script_api(
            home,
            "repos/team/repo/issues/8/comments?limit=50&page=1",
            &comments,
        )
    };
    // Linked before its comment, which its watch then reports.
    comments(serde_json::json!([]));
    fixture.ok(&[
        "link",
        "issue",
        "8",
        "assigned",
        "--space",
        &fixture.id("issue-watch"),
    ]);
    comments(serde_json::json!([{"id": 1, "body": "first comment"}]));
    let first = fixture.ok(&["watch", "issue", "--space", &fixture.id("issue-watch")]);
    assert_eq!(first["updates"][0]["kind"], "comment");
    state("closed");
    let closed = fixture.ok(&["watch", "--space", &fixture.id("issue-watch")]);
    assert_eq!(closed["updates"].as_array().unwrap().len(), 1);
    assert_eq!(closed["updates"][0]["kind"], "closed");
    state("open");
    let reopened = fixture.ok(&["watch", "issue", "8", "--space", &fixture.id("issue-watch")]);
    assert_eq!(reopened["updates"][0]["kind"], "reopened");
    assert!(fixture.ok(&["status", &fixture.id("issue-watch")])["completion"].is_null());
}

#[test]
fn pr_wait_reads_forgejo_ci_and_conflicts_from_the_api() {
    let fixture = Fixture::with_config(Some("[cleanup.auto]\nenabled=false\n"));
    fixture.add("api");
    git(
        &fixture.repo,
        &[
            "remote",
            "add",
            "origin",
            "https://forge.example/team/repo.git",
        ],
    );
    let home = fixture.root.path();
    install_api_curl(&home.join("bin"));
    let sha = "2".repeat(40);
    let mut pull = forgejo_pull(7, "open", "api", &sha);
    pull["mergeable"] = false.into();
    script_api(home, "repos/team/repo/pulls/7", &pull);
    script_api(
        home,
        "repos/team/repo/issues/7/comments?limit=50&page=1",
        &serde_json::json!([]),
    );
    script_api(
        home,
        "repos/team/repo/pulls/7/reviews?limit=50&page=1",
        &serde_json::json!([]),
    );
    script_api(
        home,
        &format!("repos/team/repo/commits/{sha}/status?limit=50"),
        &serde_json::json!({"total_count": 2, "statuses": [
            {"context": "rust", "status": "failure"}, {"context": "gate", "status": "pending"}
        ]}),
    );
    fixture.ok(&["link", "pr", "7", "assigned", "--space", &fixture.id("api")]);
    let watched = fixture.ok(&["watch", "pr", "--space", &fixture.id("api")]);
    let updates = watched["updates"].as_array().unwrap();
    assert_eq!(
        updates
            .iter()
            .map(|update| update["kind"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["ci_completed"],
        "{watched}"
    );
    assert!(
        updates[0]["message"]
            .as_str()
            .unwrap()
            .starts_with("rust: failure; log unavailable:")
    );
    // Forgejo also shows a PR it is still checking as not mergeable, so the
    // conflict waits for a second poll.
    let confirmed = fixture.ok(&["watch", "pr", "--space", &fixture.id("api")]);
    assert_eq!(
        confirmed["updates"].as_array().unwrap().len(),
        1,
        "{confirmed}"
    );
    assert_eq!(confirmed["updates"][0]["message"], "PR has merge conflicts");
    assert!(
        fs::read_to_string(home.join("curl-urls"))
            .unwrap()
            .starts_with("https://forge.example/api/v1/repos/team/repo/pulls/7\n")
    );
}

#[test]
fn pr_wait_reports_forgejo_reviews_when_the_ci_lookup_fails() {
    let fixture = Fixture::with_config(Some("[cleanup.auto]\nenabled=false\n"));
    fixture.add("watch");
    git(
        &fixture.repo,
        &[
            "remote",
            "add",
            "origin",
            "https://forge.example/team/repo.git",
        ],
    );
    let home = fixture.root.path();
    install_api_curl(&home.join("bin"));
    let sha = "1".repeat(40);
    let status = format!("repos/team/repo/commits/{sha}/status?limit=50");
    let checks = |rust: &str| {
        serde_json::json!({"total_count": 2, "statuses": [
            {"context": "review/default", "status": "success"}, {"context": "rust", "status": rust}
        ]})
    };
    let review = |body: &str| serde_json::json!([{"id": 1, "state": "COMMENT", "body": body, "user": {"login": "review-bot"}}]);
    let reviews = "repos/team/repo/pulls/7/reviews?limit=50&page=1";
    script_api(
        home,
        "repos/team/repo/pulls/7",
        &forgejo_pull(7, "open", "watch", &sha),
    );
    script_api(
        home,
        "repos/team/repo/issues/7/comments?limit=50&page=1",
        &serde_json::json!([]),
    );
    script_api(home, &status, &checks("pending"));
    // Linked before its review, which its watch then reports.
    script_api(home, reviews, &serde_json::json!([]));
    fixture.ok(&[
        "link",
        "pr",
        "7",
        "assigned",
        "--space",
        &fixture.id("watch"),
    ]);
    script_api(home, reviews, &review("A finding"));
    let first = fixture.ok(&["watch", "pr", "--space", &fixture.id("watch")]);
    // The passing check waits for rust.
    assert_eq!(first["updates"].as_array().unwrap().len(), 1, "{first}");
    assert_eq!(first["updates"][0]["kind"], "comment");
    // A failed CI lookup reports itself without hiding a new review.
    fs::remove_file(
        home.join("api")
            .join(status.replace(['/', '?', '&', '='], "_")),
    )
    .unwrap();
    script_api(home, reviews, &review("Another finding"));
    let second = fixture.ok(&["watch", "pr", "--space", &fixture.id("watch")]);
    assert_eq!(second["updates"][0]["kind"], "comment", "{second}");
    assert_eq!(second["updates"][1]["kind"], "lookup_failed");
    let mut conflicting = forgejo_pull(7, "open", "watch", &sha);
    conflicting["mergeable"] = false.into();
    script_api(home, "repos/team/repo/pulls/7", &conflicting);
    script_api(home, &status, &checks("failure"));
    let third = fixture.ok(&["watch", "pr", "--space", &fixture.id("watch")]);
    assert_eq!(third["updates"].as_array().unwrap().len(), 2, "{third}");
    assert_eq!(third["updates"][0]["message"], "review/default: success");
    assert!(
        third["updates"][1]["message"]
            .as_str()
            .unwrap()
            .starts_with("rust: failure; log unavailable:")
    );
    let fourth = fixture.ok(&["watch", "pr", "--space", &fixture.id("watch")]);
    assert_eq!(fourth["updates"].as_array().unwrap().len(), 1, "{fourth}");
    assert_eq!(fourth["updates"][0]["kind"], "merge_conflict");
}

#[test]
fn merged_rechecks_head_after_removal_hooks() {
    for key in ["hooks.pre_remove", "hooks.pre_resource_release"] {
        let fixture = Fixture::new();
        fs::write(
            fixture.repo.join(".shoal.toml"),
            format!("{key} = 'hook.sh'\n[resources.signing]\n"),
        )
        .unwrap();
        install_test_script(
            fixture.repo.join("hook.sh"),
            "#!/bin/sh\ngit -c user.name=Test -c user.email=test@example.invalid commit --allow-empty -m 'hook work'\n",
        );
        git(&fixture.repo, &["add", "."]);
        git_with_identity(&fixture.repo, &["commit", "-m", "hook"]);
        let workspace = fixture.add("hook");
        if key == "hooks.pre_resource_release" {
            fixture.ok(&[
                "acquire",
                "resource",
                "signing",
                "--space",
                &fixture.id("hook"),
            ]);
        }
        assert_eq!(fixture.acknowledge("hook")["type"], "ok");
        wait_pr_error(&fixture, "hook", "HEAD changed during removal hooks");
        assert!(Path::new(workspace["path"].as_str().unwrap()).exists());
    }
}

#[test]
fn manual_removal_keeps_a_branch_its_hooks_committed_to() {
    for key in ["hooks.pre_remove", "hooks.pre_resource_release"] {
        let fixture = Fixture::new();
        fs::write(
            fixture.repo.join(".shoal.toml"),
            format!("{key} = 'hook.sh'\n[resources.signing]\n"),
        )
        .unwrap();
        install_test_script(
            fixture.repo.join("hook.sh"),
            concat!(
                "#!/bin/sh\n",
                "echo work > hook-work && git add hook-work\n",
                "git -c user.name=Test -c user.email=test@example.invalid ",
                "commit -m 'hook work'\n",
            ),
        );
        git(&fixture.repo, &["add", "."]);
        git_with_identity(&fixture.repo, &["commit", "-m", "hook"]);
        let workspace = fixture.add("hook");
        if key == "hooks.pre_resource_release" {
            fixture.ok(&[
                "acquire",
                "resource",
                "signing",
                "--space",
                &fixture.id("hook"),
            ]);
        }
        // The final inspection sees the hook's commit, which only the branch has.
        let removal = fixture.ok(&["rm", "--wait", &fixture.id("hook"), "--yes"]);
        assert_eq!(removal["branch_deleted"], false);
        assert!(!Path::new(workspace["path"].as_str().unwrap()).exists());
        let branch = workspace["branch"].as_str().unwrap();
        assert_eq!(
            git(&fixture.repo, &["log", "-1", "--format=%s", branch]).trim(),
            "hook work"
        );
    }
}

#[test]
fn invalid_item_actions_fail_before_a_picker_asks_for_their_space() {
    let fixture = Fixture::new();
    fixture.add("worker");
    let picked = fixture.root.path().join("picked");
    install_test_script(
        fixture.root.path().join("bin/fzf"),
        format!("#!/bin/sh\ntouch '{}'\n", picked.display()),
    );
    for args in [
        &["issue", "comment", "--body", " "][..],
        &["pr", "comment", "--body", " "][..],
    ] {
        let mut command = fixture.command();
        command.current_dir(fixture.root.path()).args(args);
        let (output, transcript) = fixture.interactive_command(&mut command, "");
        assert!(!output.status.success(), "{args:?}: {transcript}");
        assert!(!picked.exists(), "{args:?} opened a picker");
    }
}

#[test]
fn merge_asks_before_merging_files_changed_on_both_sides() {
    let fixture = Fixture::new();
    commit_file(
        &fixture.repo,
        ".shoal.toml",
        "[conflicts]\nsensitive = ['version']\n",
    );
    let worker = fixture.add("worker");
    let path = Path::new(worker["path"].as_str().unwrap());
    commit_file(path, "version", "2\n");
    commit_file(path, "feature", "new\n");
    commit_file(&fixture.repo, "other", "main\n");
    commit_file(&fixture.repo, "version", "2\n");
    let before = git(&fixture.repo, &["rev-parse", "main"]);

    let check = fixture.run(&["--json", "conflicts", "--workspace", &fixture.id("worker")]);
    assert_eq!(check.status.code(), Some(1), "{}", printed(&check));
    let check: serde_json::Value = serde_json::from_slice(&check.stdout)
        .unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&check.stderr)));
    assert_eq!(check["conflicts"], false);
    assert_eq!(
        check["changed_on_both_sides"],
        serde_json::json!(["version"])
    );
    let status = fixture.ok(&["status", &fixture.id("worker")]);
    assert_eq!(
        status["changed_on_both_sides"]["files"],
        serde_json::json!(["version"])
    );

    let refused = fixture.run(&["merge", "-s", &fixture.id("worker")]);
    assert!(!refused.status.success());
    let (declined, transcript) =
        fixture.interactive(&["merge", "-s", &fixture.id("worker")], "n\n");
    assert!(!declined.status.success(), "{transcript}");
    assert_eq!(git(&fixture.repo, &["rev-parse", "main"]), before);
    // An agent's --yes leaves the question to whoever approves the merge.
    let binary = support::shoal_binary();
    let scoped = [
        "run",
        "--workspace",
        &fixture.id("worker"),
        "--",
        binary,
        "--json",
        "merge",
        "--yes",
    ];
    let pending = fixture.run(&scoped);
    assert_eq!(pending.status.code(), Some(2));
    let pending: serde_json::Value = serde_json::from_slice(&pending.stdout).unwrap();
    // The approver is told which sensitive files changed on both sides.
    let reason = pending["request"]["reason"].as_str().unwrap();
    assert!(reason.ends_with(": version."), "{reason}");

    assert_eq!(
        fixture.ok(&["merge", "--yes", "-s", &fixture.id("worker")])["updated"],
        true
    );
    assert_eq!(
        fs::read_to_string(fixture.repo.join("feature")).unwrap(),
        "new\n"
    );
}

#[test]
fn view_shows_linked_items_with_status_and_discussion() {
    let fixture = Fixture::with_config(Some("[cleanup.auto]\nenabled=false\n"));
    fixture.add("view");
    fixture.add_github_origin();
    let bin = fixture.root.path().join("bin");
    let root = fixture.root.path();
    // Longer than a protocol frame: lookups run in the CLI.
    let body = "Steps ".repeat(20_000);
    let review = serde_json::json!({"id":11,"node_id":"PRR_11","user":{"login":"bot"},
        "state":"CHANGES_REQUESTED","body":"One blocker","submitted_at":"t3"});
    let inline = serde_json::json!({"id":21,"pull_request_review_id":11,"user":{"login":"bot"},
        "path":"src/a.rs","line":3,"body":"Handle None","created_at":"t3"});
    let mut responses = github_pr(7, "view");
    let (runs, answer) = github_check_runs(serde_json::json!([
        {"name":"rust","status":"completed","conclusion":"failure","details_url":"rust/1"}
    ]));
    responses.insert(runs, answer);
    let pull = &mut responses["GET repos/team/project/pulls/7"]["body"];
    pull["mergeable"] = serde_json::json!(false);
    pull["title"] = serde_json::json!("Fix crash");
    pull["auto_merge"] = serde_json::json!({"merge_method": "rebase"});
    let pages = "?per_page=100&page=1";
    let views = serde_json::json!({
        "GET repos/team/project/issues/3": {"body": {"number":3,"title":"Crash","body":body,
            "state":"open","user":{"login":"ann"},"labels":[{"name":"bug"}],"created_at":"t0"}},
        format!("GET repos/team/project/issues/3/comments{pages}"): {"body": [{"id":31,
            "user":{"login":"bob"},"created_at":"t1","body":"Same here"}]},
        // The forge answers for another issue than the one asked for.
        "GET repos/team/project/issues/9": {"body": {"number":3}},
        format!("GET repos/team/project/issues/9/comments{pages}"): {"body": []},
        format!("GET repos/team/project/pulls/7/reviews{pages}"): {"body": [review]},
        format!("GET repos/team/project/pulls/7/comments{pages}"): {"body": [inline]},
        "POST graphql": {"body": {"data":{"repository":{"pullRequest":{"reviewThreads":{
            "pageInfo":{"hasNextPage":false,"endCursor":null},
            "nodes":[{"id":"T_1","isResolved":false,"comments":{
                "pageInfo":{"hasNextPage":false,"endCursor":null},"nodes":[{"databaseId":21}]}}]}}}}}},
        "GET user": {"body": {"login":"me"}},
        format!("GET repos/team/project/issues/3/reactions{pages}"):
            {"body": [{"id":1,"content":"heart","user":{"login":"me"}}]},
        format!("GET repos/team/project/issues/7/reactions{pages}"): {"body": []},
        format!("GET repos/team/project/issues/comments/31/reactions{pages}"): {"body": []},
        format!("GET repos/team/project/pulls/comments/21/reactions{pages}"): {"body": []},
    });
    responses.extend(views.as_object().unwrap().clone());
    fixture.script_github(&responses);
    fixture.ok(&[
        "link",
        "issue",
        "3",
        "assigned",
        "--space",
        &fixture.id("view"),
    ]);
    fixture.ok(&[
        "link",
        "pr",
        "7",
        "assigned",
        "--space",
        &fixture.id("view"),
    ]);

    let views = fixture.ok(&["view", "--space", &fixture.id("view")]);
    let views = views.as_array().unwrap();
    assert_eq!(views.len(), 2);
    let issue = views.iter().find(|view| view["kind"] == "issue").unwrap();
    assert_eq!(issue["url"], "https://github.com/team/project/issues/3");
    assert_eq!(issue["state"], "open");
    assert_eq!(issue["body"], body);
    assert_eq!(issue["comments"][0]["body"], "Same here");
    assert_eq!(
        issue["reactions"],
        serde_json::json!([{"content": "heart", "count": 1, "reacted": true}])
    );
    let pr = views.iter().find(|view| view["kind"] == "pr").unwrap();
    assert_eq!(pr["pr"]["merge_conflicts"], true);
    assert_eq!(pr["pr"]["checks"][0]["result"], "failure");
    assert_eq!(pr["pr"]["review"], "changes_requested");
    assert_eq!(
        pr["pr"]["auto_merge"],
        serde_json::json!({"method": "rebase"})
    );
    let finding = &pr["reviews"][0]["comments"][0];
    assert_eq!(finding["path"], "src/a.rs");
    assert_eq!(
        (&finding["id"], &finding["thread"], &finding["resolved"]),
        (
            &serde_json::json!(21),
            &serde_json::json!(21),
            &serde_json::json!(false)
        )
    );
    // This forge answers no log, comparison or run lookup; tests/forge.rs
    // covers failed logs, how far a PR is behind and runs waiting for
    // approval.
    let errors = pr["errors"].as_array().unwrap();
    assert!(
        errors.iter().all(|error| {
            let error = error.as_str().unwrap();
            error.starts_with("rust: log unavailable: ")
                || error.starts_with("behind lookup failed: ")
                || error.starts_with("waiting CI runs lookup failed: ")
        }),
        "{pr}"
    );

    let status = fixture.ok(&["status", &fixture.id("view")]);
    assert_eq!(status["issue_states"][0]["state"], "open");

    let brief = fixture.ok(&[
        "view",
        "pr",
        "--no-comments",
        "--space",
        &fixture.id("view"),
    ]);
    assert_eq!(brief.as_array().unwrap().len(), 1);
    assert!(brief[0].get("reviews").is_none());

    let text = fixture.run(&["view", "pr", "7", "--space", &fixture.id("view")]);
    assert!(text.status.success());
    let text = String::from_utf8_lossy(&text.stdout);
    assert!(text.contains("PR #7: Fix crash"), "{text}");
    assert!(text.contains("Branch:   view → main"), "{text}");
    assert!(text.contains(", auto-merge (rebase)"), "{text}");
    assert!(
        text.contains("src/a.rs:3 · bot · t3 · comment 21 · unresolved"),
        "{text}"
    );

    // Ctrl-V in the picker views one of the workspace's items, chosen
    // among them with Enter, or with $VIEW_KEY.
    install_test_script(
        bin.join("fzf"),
        r#"#!/bin/sh
cat > "$HOME/picker-input"
case "$*" in
*'View> '*)
  cp "$HOME/picker-input" "$HOME/view-rows"
  printf '%s\n' "$VIEW_KEY"
  grep /pull/ "$HOME/picker-input" ;;
*) echo ctrl-v; head -n 1 "$HOME/picker-input" ;;
esac
"#,
    );
    let (output, transcript) = fixture.terminal_command(fixture.command().arg("list"), "", true);
    assert!(output.status.success(), "{transcript}");
    let rows = fs::read_to_string(root.join("view-rows")).unwrap();
    assert_eq!(rows.lines().count(), 2, "{rows}");
    assert!(
        rows.contains("Issue") && rows.contains("#3  Crash") && rows.contains("#7"),
        "{rows}"
    );
    assert!(transcript.contains("PR #7: Fix crash"), "{transcript}");
    assert!(!transcript.contains("Same here"), "{transcript}");

    // `--web` opens the selected items in the browser and prints each URL,
    // without waiting for an opener that runs the browser until it closes.
    let opened = root.join("opened");
    let release = root.join("release");
    assert!(
        Command::new("mkfifo")
            .arg(&release)
            .status()
            .unwrap()
            .success()
    );
    install_test_script(
        bin.join(if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        }),
        r#"#!/bin/sh
printf '%s\n' "$1" >> "$HOME/opened"
cat "$HOME/release" > /dev/null
"#,
    );
    let opened_lines = || {
        fs::read_to_string(&opened)
            .map(|text| text.lines().count())
            .unwrap_or(0)
    };
    let mut web = fixture.command();
    web.args([
        "view",
        "issue",
        "3",
        "--web",
        "--space",
        &fixture.id("view"),
    ]);
    let (output, transcript) = fixture.terminal_command(&mut web, "", true);
    assert!(output.status.success(), "{transcript}");
    let issue = "https://github.com/team/project/issues/3";
    assert!(transcript.contains(issue), "{transcript}");
    wait_until("the opener's first URL", || opened_lines() == 1);
    fs::write(&release, "").unwrap();
    let mut web = fixture.command();
    web.args([
        "--json",
        "view",
        "pr",
        "7",
        "--web",
        "--space",
        &fixture.id("view"),
    ]);
    let (output, transcript) = fixture.terminal_command(&mut web, "", false);
    assert!(output.status.success(), "{transcript}");
    let pr = "https://github.com/team/project/pull/7";
    let web: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(web, serde_json::json!([pr]));
    wait_until("the opener's second URL", || opened_lines() == 2);
    fs::write(&release, "").unwrap();
    // Ctrl-O in the chooser opens the chosen item instead.
    let (output, transcript) = fixture.terminal_command(
        fixture.command().arg("list").env("VIEW_KEY", "ctrl-o"),
        "",
        true,
    );
    assert!(output.status.success(), "{transcript}");
    assert!(!transcript.contains("PR #7: Fix crash"), "{transcript}");
    wait_until("the chooser's URL", || opened_lines() == 3);
    fs::write(&release, "").unwrap();
    assert_eq!(
        fs::read_to_string(&opened).unwrap(),
        format!("{issue}\n{pr}\n{pr}\n")
    );
    // Without an opener the URL is still printed, and the command fails.
    let nothing = root.join("no-programs");
    fs::create_dir(&nothing).unwrap();
    let missing = fixture
        .command()
        .env("PATH", &nothing)
        .args([
            "view",
            "issue",
            "3",
            "--web",
            "--space",
            &fixture.id("view"),
        ])
        .output()
        .unwrap();
    assert!(!missing.status.success(), "{}", printed(&missing));
    assert!(
        String::from_utf8_lossy(&missing.stdout).contains(issue),
        "{}",
        printed(&missing)
    );
    // A workspace process cannot open windows on the user's screen.
    let scoped = fixture.run(&[
        "run",
        "--workspace",
        &fixture.id("view"),
        "--",
        support::shoal_binary(),
        &fixture.id("view"),
        "--web",
    ]);
    assert!(!scoped.status.success());

    // An unreadable item reports its error and fails the command.
    let missing = fixture.run(&[
        "--json",
        "view",
        "issue",
        "9",
        "--space",
        &fixture.id("view"),
    ]);
    assert_eq!(missing.status.code(), Some(1));
    let missing: Value = serde_json::from_slice(&missing.stdout).unwrap();
    assert!(
        !missing[0]["errors"].as_array().unwrap().is_empty(),
        "{missing}"
    );
}

#[test]
fn merged_base_prs_retarget_and_restack_the_workspaces_stacked_on_them_on_github() {
    restack_on_merge(true, &[(1, "lower", "main")], "lower");
}

#[test]
fn merged_base_prs_retarget_and_restack_the_workspaces_stacked_on_them_on_forgejo() {
    restack_on_merge(false, &[(1, "lower", "main")], "lower");
}

#[test]
fn a_base_pr_from_another_branch_retargets_the_prs_stacked_on_it() {
    restack_on_merge(false, &[(1, "lower-stacked", "main")], "lower-stacked");
}

#[test]
fn chained_base_prs_retarget_the_prs_stacked_on_them_past_every_merged_branch() {
    let chain = [(1, "lower", "main"), (3, "lower-2", "lower")];
    restack_on_merge(false, &chain, "lower-2");
}

/// Merge the PRs of the `lower` workspace, each a number with its head and
/// base branch, and check that `upper`, whose PR targets `upper_base`, is
/// restacked and its PR retargeted to `main`.
fn restack_on_merge(github: bool, lower_prs: &[(u64, &str, &str)], upper_base: &str) {
    // Both forges read and PATCH the PR through their API with the token.
    let mut fixture = Fixture::with_config(Some(
        "machine.forges.\"github.com\".user_token = \"secret123\"\n\
             machine.forges.\"forge.example\".user_token = \"secret123\"\n\
             [cleanup.auto]\nenabled=false\n",
    ));
    let lower = fixture.add("lower");
    let repo = fixture.repo.to_str().unwrap().to_owned();
    fixture.ok(&["create", &repo, "--branch", "upper", "--base", "lower"]);
    let origin = if github {
        "git@github.com:team/project.git"
    } else {
        "https://forge.example/team/project.git"
    };
    git(&fixture.repo, &["remote", "add", "origin", origin]);
    git(
        &fixture.repo,
        &[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/main",
        ],
    );
    let root = fixture.root.path().to_owned();
    let bin = root.join("bin");
    fs::create_dir_all(&bin).unwrap();
    install_api_curl(&bin);
    let fake_api = fs::read_to_string(bin.join("curl")).unwrap();
    install_test_script(
        bin.join("curl"),
        fake_api.replacen(
            "cat >/dev/null\n",
            r#"case "$*" in *PATCH*)
  printf '%s\n' "$@" > "$HOME/curl-args"; cat > "$HOME/curl-stdin"
  echo "2 main" >> "$HOME/edits"; printf '{}\n0 200'; exit;;
esac
cat >/dev/null
"#,
            1,
        ),
    );
    let head = git(
        Path::new(lower["path"].as_str().unwrap()),
        &["rev-parse", "HEAD"],
    );
    let head = head.trim();
    for (number, _, _) in lower_prs {
        let commits = if github {
            format!("repos/team/project/pulls/{number}/commits?per_page=100&page=1")
        } else {
            format!("repos/team/project/pulls/{number}/commits?limit=50&page=1")
        };
        script_api(&root, &commits, &serde_json::json!([{"sha": head}]));
    }
    let write_pr = |number: u64, state: &str, head_branch: &str, base: &str| {
        let mut rest = forgejo_pull(number, &state.to_lowercase(), head_branch, head);
        rest["base"]["ref"] = base.into();
        rest["head"]["repo"]["full_name"] = "team/project".into();
        script_api(&root, &format!("repos/team/project/pulls/{number}"), &rest);
    };
    for &(number, head_branch, base) in lower_prs {
        write_pr(number, "Open", head_branch, base);
        let number = number.to_string();
        fixture.ok(&[
            "link",
            "pr",
            &number,
            "assigned",
            "--space",
            &fixture.id("lower"),
        ]);
    }
    write_pr(2, "Open", "upper", upper_base);
    fixture.ok(&[
        "link",
        "pr",
        "2",
        "assigned",
        "--space",
        &fixture.id("upper"),
    ]);
    fixture.restart();
    assert_eq!(
        fixture.ok(&["status", &fixture.id("upper")])["workspace"]["base_workspace"]["name"],
        "lower"
    );

    for &(number, head_branch, base) in lower_prs {
        write_pr(number, "Merged", head_branch, base);
    }
    fixture.restart();
    wait_until("restacked upper", || {
        fixture.ok(&["status", &fixture.id("upper")])["workspace"]["base_workspace"].is_null()
    });
    let edits = fs::read_to_string(root.join("edits")).unwrap();
    assert_eq!(edits, "2 main\n");
    let (api, authorization) = if github {
        ("https://api.github.com", "Bearer secret123")
    } else {
        ("https://forge.example/api/v1", "token secret123")
    };
    let args = fs::read_to_string(root.join("curl-args")).unwrap();
    assert!(args.contains("PATCH\n"), "{args}");
    assert!(args.contains("{\"base\":\"main\"}\n"), "{args}");
    assert!(
        args.contains(&format!("{api}/repos/team/project/pulls/2\n")),
        "{args}"
    );
    assert!(!args.contains("secret123"), "{args}");
    let config = fs::read_to_string(root.join("curl-stdin")).unwrap();
    assert_eq!(
        config,
        format!("header = \"Authorization: {authorization}\"\n")
    );
    // A PR activity lookup that failed around the restart may report
    // before the update the restack queued.
    let updates = fixture.ok(&[
        "watch",
        "pr",
        "--space",
        &fixture.id("upper"),
        "--timeout",
        "1",
    ]);
    let update = updates["updates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|update| update["kind"] == "base_merged")
        .unwrap_or_else(|| panic!("{updates}"));
    let message = update["message"].as_str().unwrap();
    assert!(message.contains(head), "{message}");
    let events = fixture
        .command()
        .args(["--json", "internal", "events"])
        .output()
        .unwrap();
    let restacked = String::from_utf8(events.stdout)
        .unwrap()
        .lines()
        .any(|line| {
            let event: Value = serde_json::from_str(line).unwrap();
            event["kind"] == "base_changed" && event["name"] == "upper" && event["cause"] == "pr"
        });
    assert!(restacked);
}

#[test]
fn failed_restacks_are_reported_even_when_pr_cleanup_is_disabled() {
    let mut fixture = Fixture::with_config(Some("[cleanup.auto]\nenabled=false\n"));
    let lower = fixture.add("lower");
    let repo = fixture.repo.to_str().unwrap().to_owned();
    fixture.ok(&["create", &repo, "--branch", "upper", "--base", "lower"]);
    fixture.add_github_origin();
    let root = fixture.root.path().to_owned();
    // Fail the requests whose URL contains the pattern in ~/fail, with
    // curl's HTTP error, which the forge client does not send again.
    install_test_script(
        root.join("bin/curl"),
        "#!/bin/sh\nfor arg; do url=$arg; done\n\
         [ -e \"$HOME/fail\" ] && case \"$url\" in *\"$(cat \"$HOME/fail\")\"*) echo failed >&2; exit 22;; esac\n\
         exec \"$HOME/forge.py\" \"$@\"\n",
    );
    let head = git(
        Path::new(lower["path"].as_str().unwrap()),
        &["rev-parse", "HEAD"],
    );
    let prs = std::cell::RefCell::new(serde_json::Map::new());
    let write_pr =
        |fixture: &Fixture, number: u64, state: &str, branch: &str, base: &str, commit: &str| {
            let pull = format!("repos/team/project/pulls/{number}");
            let mut prs = prs.borrow_mut();
            prs.insert(
                format!("GET {pull}"),
                serde_json::json!({"body": {"number": number, "title": "Stacked",
                "state": if state == "open" { "open" } else { "closed" },
                "merged": state == "merged", "labels": [],
                "head": {"ref": branch, "repo": {"full_name": "team/project"}},
                "base": {"ref": base}}}),
            );
            prs.insert(
                format!("GET {pull}/commits?per_page=100&page=1"),
                serde_json::json!({"body": [{"sha": commit}]}),
            );
            prs.insert(format!("PATCH {pull}"), serde_json::json!({"body": {}}));
            fixture.script_github(&prs);
        };
    write_pr(&fixture, 1, "open", "lower", "main", head.trim());
    write_pr(&fixture, 2, "open", "upper", "lower", head.trim());
    fixture.ok(&[
        "link",
        "pr",
        "1",
        "assigned",
        "--space",
        &fixture.id("lower"),
    ]);
    fixture.ok(&[
        "link",
        "pr",
        "2",
        "assigned",
        "--space",
        &fixture.id("upper"),
    ]);
    fs::write(
        root.join(".config/shoal/config.toml"),
        "[cleanup.auto]\nenabled=false\n[cleanup.pr]\nenabled=false\n",
    )
    .unwrap();
    // An unknown merge holds the base back and records why, without alerts.
    write_pr(&fixture, 1, "merged", "lower", "main", head.trim());
    fs::write(root.join("fail"), "commits").unwrap();
    fixture.restart();
    wait_until("recorded merge lookup failure", || {
        fixture.ok(&["status", &fixture.id("lower")])["pr_cleanup"]["error"]
            .as_str()
            .is_some_and(|error| error.contains("could not check whether"))
    });
    assert!(
        fixture
            .ok(&["alert", "list", "--unread"])
            .as_array()
            .unwrap()
            .is_empty()
    );
    // A merge that left out the base's HEAD keeps the stack, since rebasing
    // onto it would drop the missing commits.
    fs::remove_file(root.join("fail")).unwrap();
    write_pr(&fixture, 1, "merged", "lower", "main", &"0".repeat(40));
    fixture.restart();
    wait_until("recorded unmerged base HEAD", || {
        fixture.ok(&["status", &fixture.id("lower")])["pr_cleanup"]["error"]
            .as_str()
            .is_some_and(|error| error.contains("do not contain the base workspace's HEAD"))
    });
    assert_eq!(
        fixture.ok(&["status", &fixture.id("upper")])["workspace"]["base_workspace"]["name"],
        "lower"
    );
    // A failure after the merge is confirmed is reported: the merged PR now
    // has no base branch, so looking up the branch it merged into fails. A
    // failed retarget of the stacked PR would not do, since the restack only
    // reports it in the stacked workspace's update.
    write_pr(&fixture, 1, "merged", "lower", "", head.trim());
    fixture.restart();
    wait_until("reported restack failure", || {
        fixture.ok(&["status", &fixture.id("lower")])["pr_cleanup"]["error"]
            .as_str()
            .is_some_and(|error| error.contains("has no head or base branch"))
    });
    assert_eq!(
        fixture.ok(&["status", &fixture.id("upper")])["workspace"]["base_workspace"]["name"],
        "lower"
    );
    // Recovery restacks and clears the recorded error.
    write_pr(&fixture, 1, "merged", "lower", "main", head.trim());
    fixture.restart();
    wait_until("restack after recovery", || {
        let lower = fixture.ok(&["status", &fixture.id("lower")]);
        lower["pr_cleanup"]["error"].is_null()
            && fixture.ok(&["status", &fixture.id("upper")])["workspace"]["base_workspace"]
                .is_null()
    });
}

#[test]
fn a_fork_prs_head_opens_in_one_workspace_at_a_commit() {
    // The number of the review `review run` queued, as its output names it.
    let review_number = |output: &Output| {
        let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
        stdout
            .split_whitespace()
            .skip_while(|word| *word != "Review")
            .nth(1)
            .unwrap_or_else(|| panic!("{stdout}"))
            .to_owned()
    };
    let fixture = Fixture::with_config(Some(
        "agent.default = 'reviewer'\n[agents.reviewer]\ncommand = ['sh']\nreview = ['-c', 'exit 1', '{prompt}']\n[agents.worker]\ncommand = ['sh', '-c', 'git rev-parse HEAD > \"$HOME/agent-head\"', 'worker']\n[commands]\nreview = ['printf', '%s\\n', '{diff_base}']\n",
    ));
    let author = forge_origin(&fixture);
    let remote = fixture.root.path().join("origin.git");
    // A fork's head reaches the repository only under the PR's ref.
    let push_fork_head = |file: &str| {
        git(&author, &["switch", "-q", "--detach", "main"]);
        fs::write(author.join(file), "fork\n").unwrap();
        git(&author, &["add", file]);
        git_with_identity(&author, &["commit", "-qm", file]);
        let head = git(&author, &["rev-parse", "HEAD"]).trim().to_owned();
        git(&remote, &["fetch", "-q", author.to_str().unwrap(), &head]);
        git(&remote, &["update-ref", "refs/pull/8/head", &head]);
        head
    };
    let bin = fixture.root.path().join("bin");
    install_api_curl(&bin);
    let script = |head: &str| {
        let mut pull = forgejo_pull(8, "open", "topic", head);
        pull["head"]["repo"]["full_name"] = "someone/project".into();
        script_api(fixture.root.path(), "repos/team/project/pulls/8", &pull);
    };
    let path = format!(
        "{}:{}",
        bin.display(),
        support::runner_path().to_string_lossy()
    );
    let url = "https://forge.example/team/project/pulls/8";
    let run = |args: &[&str]| {
        fixture
            .command()
            .args(args)
            .current_dir(&fixture.repo)
            .env("PATH", &path)
            .output()
            .unwrap()
    };
    let first = push_fork_head("first");
    script(&first);
    let output = run(&["review", "run", "--pr", "8", "--agent", "reviewer"]);
    assert!(output.status.success(), "{}", printed(&output));
    let ended = fixture.ok(&["watch", "review", "1"]);
    assert_eq!(ended["head"], first, "{ended}");
    // Named after the PR's title, in a directory named after its number.
    let workspace = &fixture.ok(&["status", &fixture.id("PR 8")])["workspace"];
    assert!(
        workspace["path"].as_str().unwrap().ends_with("/pr-8"),
        "{workspace}"
    );
    assert_eq!(workspace["branch"], Value::Null);
    assert_eq!(workspace["at"]["made_for"], serde_json::json!({"pr": 8}));
    assert_eq!(workspace["setup_skipped"], true);
    // Its diff, and a manual review's {diff_base}, compare with the PR's base.
    assert_eq!(
        workspace["checkout"]["base"]["reference"],
        "refs/remotes/origin/main"
    );
    let pr = serde_json::json!({"kind": "pr", "url": url, "title": "PR 8"});
    assert_eq!(workspace["links"]["prs"], serde_json::json!([pr]));

    // Adding the PR reuses its workspace, where an agent of its own starts
    // at the PR's head.
    let output = run(&["--json", "create", url]);
    assert!(output.status.success(), "{}", printed(&output));
    let added: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(added["id"], workspace["id"]);
    let output = fixture
        .command()
        .args(["start", url, "--agent", "worker", "--here"])
        .current_dir(&fixture.repo)
        .env("PATH", &path)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", printed(&output));
    let agent_head = fs::read_to_string(fixture.root.path().join("agent-head")).unwrap();
    assert_eq!(agent_head.trim(), first);
    assert_eq!(fixture.ok(&["list"]).as_array().unwrap().len(), 1);
    // On a terminal too, the PR settles what the addition opens.
    let (output, transcript) = fixture.interactive_command(
        fixture
            .command()
            .args(["create", url])
            .current_dir(&fixture.repo)
            .env("PATH", &path),
        "",
    );
    assert!(output.status.success(), "{} {transcript}", printed(&output));
    assert!(!transcript.contains("Workspace>"), "{transcript}");
    let output = run(&["create", url, "--git-profile", "work"]);
    assert!(!output.status.success());

    // A moved head moves the workspace with it.
    let second = push_fork_head("second");
    script(&second);
    let output = run(&["review", "run", url, "--agent", "reviewer", "--no-post"]);
    assert!(output.status.success(), "{}", printed(&output));
    fixture.ok(&["watch", "review", &review_number(&output)]);
    let moved = &fixture.ok(&["status", &fixture.id("PR 8")])["workspace"];
    assert_eq!(moved["id"], workspace["id"]);
    assert_eq!(moved["at"]["commit"], second);
    assert_eq!(fixture.ok(&["list"]).as_array().unwrap().len(), 1);
    // A manual review compares the PR's head with its base.
    let output = run(&["review", "run", url, "--manual"]);
    assert!(output.status.success(), "{}", printed(&output));
    let main = git(&remote, &["rev-parse", "main"]);
    assert_eq!(String::from_utf8_lossy(&output.stdout), main);

    // A review reads the PR's head, not what was committed on top of it.
    let moved_path = PathBuf::from(moved["path"].as_str().unwrap());
    fs::write(moved_path.join("local"), "local\n").unwrap();
    git(&moved_path, &["add", "local"]);
    git_with_identity(&moved_path, &["commit", "-qm", "local"]);
    let output = run(&["review", "run", url, "--agent", "reviewer", "--no-post"]);
    assert!(output.status.success(), "{}", printed(&output));
    let ended = fixture.ok(&["watch", "review", &review_number(&output)]);
    assert_eq!(ended["head"], second, "{ended}");
    // A manual review reads the checkout, so it refuses one past the PR's head.
    let output = run(&["review", "run", url, "--manual"]);
    assert!(!output.status.success());

    // Adding the PR runs its setup hooks once; reviewing it reopens the
    // workspace without running them again.
    fixture.ok(&["rm", "--wait", &fixture.id("PR 8"), "--yes"]);
    let local = fixture.root.path().join("local.toml");
    let hook = fixture.root.path().join("post-setup.sh");
    install_test_script(&hook, "#!/bin/sh\necho ran >> \"$HOME/post-setup-ran\"\n");
    fs::write(&local, format!("hooks.post_setup = '{}'\n", hook.display())).unwrap();
    fixture.save_local_config(fixture.repo.to_str().unwrap(), &local);
    let output = run(&["create", url]);
    assert!(output.status.success(), "{}", printed(&output));
    let output = run(&["review", "run", url, "--agent", "reviewer", "--no-post"]);
    assert!(output.status.success(), "{}", printed(&output));
    let ran = fs::read_to_string(fixture.root.path().join("post-setup-ran")).unwrap();
    assert_eq!(ran, "ran\n");
}

#[test]
fn an_apps_workspace_linking_a_pr_takes_its_title_without_a_name() {
    let fixture = Fixture::new();
    forge_origin(&fixture);
    install_api_curl(&fixture.root.path().join("bin"));
    let pull = forgejo_pull(7, "open", "fix", &"7".repeat(40));
    script_api(fixture.root.path(), "repos/team/project/pulls/7", &pull);
    fixture.ok(&["list"]);
    let start = shoal_protocol::protocol::OperationMethod::StartWorkspace {
        repository: fixture.repo.to_str().unwrap().into(),
        start: shoal_protocol::protocol::operations::WorkspaceStart::Name("app-pr".into()),
        base: Some("HEAD".into()),
        path: None,
        git_profile: None,
        parent: None,
        options: Default::default(),
        issue: None,
        claim: Default::default(),
        pr: Some(
            "https://forge.example/team/project/pulls/7"
                .parse()
                .unwrap(),
        ),
        agent: None,
        waiting: None,
        blockers: Vec::new(),
        env: None,
        queue_entry: None,
    };

    let started = tokio::runtime::Runtime::new()
        .unwrap()
        .block_on(shoal_client::connection::request::<
            shoal_protocol::protocol::operations::StartedWorkspace,
        >(&fixture.connector(), start))
        .unwrap();

    assert_eq!(started.workspace.name, "PR 7");
    assert_eq!(
        started.workspace.branch().map(|b| b.as_str()),
        Some("app-pr")
    );
}
