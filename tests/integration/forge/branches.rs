use std::{collections::BTreeMap, path::PathBuf, process::Output};

use serde_json::{Value, json};

use super::{Fixture, Forge};
use crate::support::{git, git_with_identity, printed, repository_with};

const UNFETCHED: &str = "f00df00df00df00df00df00df00df00df00df00d";

struct Branches {
    fixture: Fixture,
    heads: BTreeMap<&'static str, String>,
}

impl Branches {
    fn new(config: &str) -> Self {
        let fixture = Fixture::new(Forge::Forgejo, config);
        let checkout = fixture.repo.clone();
        let mut heads = BTreeMap::new();
        for (branch, file) in [("squashed", "a"), ("rebased", "b"), ("unmerged", "c")] {
            git(&checkout, &["switch", "-q", "-c", branch, "main"]);
            commit(&checkout, file);
            heads.insert(branch, head(&checkout));
        }
        git(&checkout, &["switch", "-q", "main"]);
        git(&checkout, &["merge", "-q", "--squash", "squashed"]);
        git_with_identity(&checkout, &["commit", "-q", "-m", "Squash a"]);
        git_with_identity(&checkout, &["cherry-pick", "rebased"]);
        heads.insert("main", head(&checkout));
        let topic = fixture.topic();
        commit(&topic, "d");
        heads.insert("topic", head(&topic));
        let branches = Self { fixture, heads };
        git(
            branches.fixture.root.path(),
            &[
                "init",
                "--quiet",
                "--bare",
                branches.remote().to_str().unwrap(),
            ],
        );
        branches.publish();
        branches.respond(&[], &[]);
        branches
    }

    fn remote(&self) -> PathBuf {
        self.fixture.root.path().join("forge/git/team/project.git")
    }

    fn publish(&self) {
        let remote = self.remote();
        let refspecs = (self.heads.iter()).map(|(name, head)| format!("{head}:refs/heads/{name}"));
        let args = ["push", "--quiet", "--force", remote.to_str().unwrap()];
        let args: Vec<String> = args.into_iter().map(String::from).chain(refspecs).collect();
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        git(&self.fixture.repo, &args);
    }

    fn pushed(&self, branch: &str) -> Option<String> {
        let refs = git(
            &self.remote(),
            &[
                "for-each-ref",
                "--format=%(objectname)",
                &format!("refs/heads/{branch}"),
            ],
        );
        refs.lines().next().map(str::to_owned)
    }

    /// Have the forge list the fixture's branches and `more`, each as
    /// `(name, commit, protected)`, with the open `pulls`, each as
    /// `(number, head, head repository, base)`.
    fn respond(&self, more: &[(&str, &str, bool)], pulls: &[(u64, &str, &str, &str)]) {
        self.respond_at(&self.heads, more, pulls);
    }

    fn respond_at(
        &self,
        heads: &BTreeMap<&str, String>,
        more: &[(&str, &str, bool)],
        pulls: &[(u64, &str, &str, &str)],
    ) {
        let mut listed: Vec<_> = (heads.iter())
            .map(|(name, head)| (*name, head.as_str(), *name == "main"))
            .collect();
        listed.extend_from_slice(more);
        let branches: Vec<_> = (listed.iter())
            .map(|(name, head, protected)| {
                json!({"name": name, "protected": protected,
                    "commit": {"id": head, "timestamp": "2026-11-18T10:00:00Z"}})
            })
            .collect();
        let pulls: Vec<_> = (pulls.iter())
            .map(|(number, head, repository, base)| {
                json!({"number": number, "head": {"ref": head, "repo": {"full_name": repository}},
                    "base": {"ref": base}})
            })
            .collect();
        let mut responses = json!({
            "GET repos/team/project/branches?limit=50&page=1": {"body": branches},
            "GET repos/team/project/pulls?state=open&limit=50&page=1": {"body": pulls},
            "GET repos/team/project": {"body": {"default_branch": "main"}},
        });
        for (name, head, _) in &listed {
            let path = format!("repos/team/project/branches/{name}");
            responses[format!("GET {path}")] = json!({"body": {"commit": {"id": head}}});
            responses[format!("DELETE {path}")] = json!({"status": 204});
        }
        self.fixture.respond(responses);
    }

    fn listed(&self, args: &[&str]) -> BTreeMap<String, Value> {
        let topic = self.fixture.id("topic");
        let listed = self
            .fixture
            .ok(&[&["branch", "ls", "--space", &topic], args].concat());
        (listed.as_array().unwrap().iter())
            .map(|branch| (branch["name"].as_str().unwrap().to_owned(), branch.clone()))
            .collect()
    }

    fn delete(&self, args: &[&str]) -> Output {
        let topic = self.fixture.id("topic");
        let args = [&["branch", "delete", "--space", &topic][..], args].concat();
        self.fixture.run(&args)
    }

    fn delete_as(&self, space: &str, args: &[&str]) -> Output {
        let id = self.fixture.id(space);
        let env = self.fixture.ok(&["internal", "env", &id]);
        let mut command = self.fixture.command();
        for (name, value) in env.as_object().unwrap() {
            command.env(name, value.as_str().unwrap());
        }
        let path = self.fixture.ok(&["status", &id])["workspace"]["path"].clone();
        command.current_dir(PathBuf::from(path.as_str().unwrap()));
        let args = [&["--json", "branch", "delete"][..], args].concat();
        self.fixture.output(command.args(args))
    }

    fn deleted(&self) -> Vec<String> {
        self.deletions()
            .into_iter()
            .map(|(branch, _)| branch)
            .collect()
    }

    fn deletions(&self) -> Vec<(String, String)> {
        let pushes = self.fixture.requests();
        let pushes = (pushes.iter()).filter(|request| request[0] == "PUSH team/project");
        let deletions = pushes.flat_map(|push| {
            let login = push[2].as_str().unwrap().to_owned();
            let updates = push[1].as_array().unwrap().clone();
            updates.into_iter().filter_map(move |update| {
                let (_, deleted) = update
                    .as_str()?
                    .split_once(" 0000000000000000000000000000000000000000 refs/heads/")?;
                Some((deleted.to_owned(), login.clone()))
            })
        });
        deletions.collect()
    }
}

fn commit(repo: &std::path::Path, file: &str) {
    std::fs::write(repo.join(file), format!("{file}\n")).unwrap();
    git(repo, &["add", file]);
    git_with_identity(repo, &["commit", "-q", "-m", file]);
}

fn head(repo: &std::path::Path) -> String {
    git(repo, &["rev-parse", "HEAD"]).trim().to_owned()
}

fn decided(listed: &BTreeMap<String, Value>) -> BTreeMap<&str, Value> {
    (listed.iter())
        .map(|(name, branch)| {
            let decided = json!([
                branch["merged"],
                branch["default"],
                branch["protected"],
                branch["open_prs"],
                branch["space"]["state"]
            ]);
            (name.as_str(), decided)
        })
        .collect()
}

#[test]
fn branch_ls_says_what_decides_whether_each_branch_can_go() {
    let branches = Branches::new("");
    branches.respond(
        &[("gone", UNFETCHED, false)],
        &[(7, "topic", "team/project", "main")],
    );
    let listed = branches.listed(&[]);
    assert_eq!(
        decided(&listed),
        BTreeMap::from([
            ("gone", json!([null, false, false, [], null])),
            ("main", json!([true, true, true, [], null])),
            ("rebased", json!([true, false, false, [], null])),
            ("squashed", json!([true, false, false, [], null])),
            ("topic", json!([false, false, false, [7], "active"])),
            ("unmerged", json!([false, false, false, [], null])),
        ])
    );
    let topic = &listed["topic"];
    assert_eq!(
        (&topic["head"], &topic["space"]["id"]),
        (
            &json!(branches.heads["topic"]),
            &json!(branches.fixture.id("topic"))
        ),
        "{topic}"
    );
    let reads = branches.fixture.requests();
    assert!(
        reads.iter().all(|request| request[2] == "token usertoken"),
        "{reads:?}"
    );

    let names = |args: &[&str]| -> Vec<String> { branches.listed(args).into_keys().collect() };
    assert_eq!(names(&["--merged"]), ["main", "rebased", "squashed"]);
    assert_eq!(names(&["--unmerged"]), ["topic", "unmerged"]);
    let rows = branches
        .fixture
        .run(&["branch", "ls", "--space", &branches.fixture.id("topic")]);
    let text = String::from_utf8_lossy(&rows.stdout);
    let row = |name: &str| {
        text.lines()
            .find(|line| line.starts_with(name))
            .unwrap_or("")
    };
    assert!(row("topic ").contains("pr7"), "{text}");
    assert!(row("main ").contains("default"), "{text}");
}

#[test]
fn merged_deletion_needs_confirmation_only_for_a_nonempty_plan() {
    let branches = Branches::new("");
    let mut heads = branches.heads.clone();
    heads.insert("topic", heads["main"].clone());
    let pulls = [(7, "topic", "someone/project", "rebased")];
    branches.respond_at(&heads, &[], &pulls);
    let refused = branches.delete(&["--merged", "--json"]);
    assert!(!refused.status.success(), "{}", printed(&refused));
    let message = printed(&refused).to_string();
    assert!(
        message.contains("--yes") && message.contains("squashed"),
        "{message}"
    );
    assert_eq!(branches.deleted(), Vec::<String>::new());

    let mut stale = heads.clone();
    stale.insert("squashed", heads["main"].clone());
    branches.respond_at(&stale, &[], &pulls);
    let failed = branches.delete(&["--merged", "--yes"]);
    assert!(!failed.status.success(), "{}", printed(&failed));
    let preview = String::from_utf8_lossy(&failed.stderr);
    let planned = format!("squashed  {}", &stale["squashed"][..12]);
    assert!(preview.contains(&planned), "{preview}");
    assert_eq!(branches.deleted(), Vec::<String>::new());

    branches.respond_at(&heads, &[], &pulls);
    let deleted = branches
        .fixture
        .ok(&["branch", "delete", "--merged", "--yes", "-r", "repo"]);
    assert_eq!(
        deleted,
        json!([{"name":"squashed", "head":heads["squashed"]}])
    );
    assert_eq!(branches.deleted(), ["squashed"]);
    assert_eq!(branches.pushed("squashed"), None);

    heads.remove("squashed");
    branches.respond_at(&heads, &[], &pulls);
    let empty = branches.delete(&["--merged"]);
    assert!(empty.status.success(), "{}", printed(&empty));
    let text = String::from_utf8_lossy(&empty.stdout);
    assert!(text.contains("No merged branches"), "{text}");
    let json = branches
        .fixture
        .ok(&["branch", "delete", "--merged", "-r", "repo"]);
    assert_eq!(json, json!([]));
    assert_eq!(branches.deleted(), Vec::<String>::new());
}

#[test]
fn merged_deletion_keeps_workspace_push_destinations_and_upstreams_in_this_repository() {
    let branches = Branches::new("");
    let topic = branches.fixture.topic();
    git(&topic, &["config", "extensions.worktreeConfig", "true"]);
    for (key, value) in [
        ("remote.tracked.url", branches.fixture.web.as_str()),
        (
            "remote.tracked.fetch",
            "+refs/heads/*:refs/remotes/tracked/*",
        ),
        ("branch.topic.remote", "tracked"),
        ("branch.topic.merge", "refs/heads/squashed"),
        ("remote.tracked.push", "topic:topic"),
        ("remote.tracked.push", "topic:rebased"),
    ] {
        git(&topic, &["config", "--worktree", "--add", key, value]);
    }
    let kept = branches.delete(&["--merged", "--yes"]);
    assert!(kept.status.success(), "{}", printed(&kept));
    assert_eq!(branches.deleted(), Vec::<String>::new());

    let fork = branches.fixture.web.replace("/team/", "/someone/");
    git(&topic, &["remote", "add", "fork", &fork]);
    git(&topic, &["config", "branch.topic.pushRemote", "fork"]);
    git(&topic, &["config", "remote.fork.push", "topic:rebased"]);
    for url in [&fork, &branches.fixture.web] {
        git(&topic, &["config", "--add", "remote.fork.pushurl", url]);
    }
    let mirrored = branches.delete(&["--merged", "--yes"]);
    assert!(mirrored.status.success(), "{}", printed(&mirrored));
    assert_eq!(branches.deleted(), Vec::<String>::new());

    git(&topic, &["config", "--unset-all", "remote.fork.pushurl"]);
    let deleted = branches.delete(&["--merged", "--yes"]);
    assert!(deleted.status.success(), "{}", printed(&deleted));
    assert_eq!(branches.deleted(), ["rebased"]);
}

#[test]
fn merged_deletion_keeps_an_implicit_upstream_at_the_push_url() {
    let branches = Branches::new("");
    let topic = branches.fixture.topic();
    let fork = branches.fixture.web.replace("/team/", "/someone/");
    git(&topic, &["remote", "add", "publish", &fork]);
    git(
        &topic,
        &["config", "remote.publish.pushurl", &branches.fixture.web],
    );
    git(&topic, &["config", "branch.topic.remote", "publish"]);
    git(
        &topic,
        &["config", "branch.topic.merge", "refs/heads/squashed"],
    );
    git(&topic, &["config", "push.default", "upstream"]);
    let deleted = branches.delete(&["--merged", "--yes"]);
    assert!(deleted.status.success(), "{}", printed(&deleted));
    assert_eq!(branches.deleted(), ["rebased"]);
}

#[test]
fn merged_deletion_keeps_branches_published_from_another_registered_repository() {
    let branches = Branches::new("");
    let fixture = &branches.fixture;
    let other = repository_with(fixture.root.path(), "upstream", &[("tracked", "base\n")]);
    fixture.ok(&["repo", "add", other.to_str().unwrap()]);
    fixture.ok(&["create", other.to_str().unwrap(), "--branch", "squashed"]);
    git(&other, &["remote", "add", "origin", &fixture.web]);
    git(&other, &["remote", "add", "fork", &fixture.web]);
    git(&other, &["config", "remote.fork.push", "squashed:rebased"]);
    git(&other, &["config", "branch.squashed.remote", "origin"]);
    git(
        &other,
        &["config", "branch.squashed.merge", "refs/heads/squashed"],
    );
    git(&other, &["config", "branch.squashed.pushRemote", "fork"]);
    let kept = branches.delete(&["--merged", "--yes"]);
    assert!(kept.status.success(), "{}", printed(&kept));
    assert_eq!(branches.deleted(), Vec::<String>::new());

    let unrelated = fixture.web.replace("/team/", "/someone/");
    git(&other, &["remote", "set-url", "origin", &unrelated]);
    git(&other, &["config", "--add", "remote.fork.push", ":"]);
    let matching = branches.delete(&["--merged", "--yes"]);
    assert!(matching.status.success(), "{}", printed(&matching));
    assert_eq!(branches.deleted(), Vec::<String>::new());

    git(&other, &["config", "--unset-all", "remote.fork.push"]);
    branches.respond(&[], &[(1, "rebased", "team/project", "main")]);
    let same_name = branches.delete(&["--merged", "--yes"]);
    assert!(same_name.status.success(), "{}", printed(&same_name));
    assert_eq!(branches.deleted(), Vec::<String>::new());

    git(&other, &["remote", "set-url", "fork", &unrelated]);
    let deleted = branches.delete(&["--merged", "--yes"]);
    assert!(deleted.status.success(), "{}", printed(&deleted));
    assert_eq!(branches.deleted(), ["squashed"]);
}

#[test]
fn branch_delete_deletes_none_while_one_cannot_go() {
    let branches = Branches::new("");
    branches.respond(
        &[
            ("kept", &branches.heads["main"].clone(), true),
            ("gone", UNFETCHED, false),
        ],
        &[
            (7, "topic", "team/project", "main"),
            (8, "unmerged", "someone/project", "rebased"),
        ],
    );
    for refused in [
        "main", "kept", "topic", "rebased", "unmerged", "gone", "missing",
    ] {
        let output = branches.delete(&["squashed", refused]);
        assert!(!output.status.success(), "{refused}: {}", printed(&output));
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains(&format!("{refused}: ")), "{stderr}");
        assert_eq!(branches.deleted(), Vec::<String>::new(), "{refused}");
    }
    branches.respond(&[], &[(9, "unmerged", "someone/project", "main")]);
    let output = branches.delete(&["squashed", "unmerged", "--force"]);
    assert!(output.status.success(), "{}", printed(&output));
    assert_eq!(branches.deleted(), ["squashed", "unmerged"]);

    branches.respond(&[], &[]);
    let mut responses: Value = serde_json::from_str(
        &std::fs::read_to_string(branches.fixture.root.path().join("forge/responses.json"))
            .unwrap(),
    )
    .unwrap();
    responses["GET repos/team/project/branches/rebased"] =
        json!({"body": {"commit": {"id": branches.heads["main"]}}});
    branches.fixture.respond(responses);
    let moved = branches.delete(&["squashed", "rebased"]);
    assert!(!moved.status.success(), "{}", printed(&moved));
    assert_eq!(branches.deleted(), Vec::<String>::new());
}

#[test]
fn branch_delete_keeps_a_branch_pushed_to_after_its_check() {
    let branches = Branches::new("");
    // The forge still reports the commit Shoal reads and checks, while a
    // push has moved the branch.
    let later = &branches.heads["unmerged"];
    git(
        &branches.remote(),
        &["update-ref", "refs/heads/squashed", later],
    );
    let output = branches.delete(&["squashed"]);
    assert!(!output.status.success(), "{}", printed(&output));
    assert_eq!(branches.deleted(), Vec::<String>::new());
    assert_eq!(branches.pushed("squashed").as_ref(), Some(later));

    let deleted = branches.delete(&["rebased"]);
    assert!(deleted.status.success(), "{}", printed(&deleted));
    assert_eq!(
        branches.deletions(),
        [("rebased".to_owned(), "token:usertoken".to_owned())]
    );
    assert_eq!(branches.pushed("rebased"), None);
}

#[test]
fn an_agent_deletes_branches_as_its_push_permission_allows() {
    let config = |push: &str| format!("[permissions]\npush = '{push}'\n{}", super::AGENT_TOKEN);
    let denied = Branches::new(&config("deny"));
    let output = denied.delete_as("topic", &["squashed"]);
    assert!(!output.status.success(), "{}", printed(&output));
    assert_eq!(denied.deleted(), Vec::<String>::new());
    drop(denied);

    let branches = Branches::new(&config("propose"));
    let pending = branches.delete_as("topic", &["--merged", "--yes"]);
    assert_eq!(pending.status.code(), Some(2), "{}", printed(&pending));
    assert_eq!(branches.deleted(), Vec::<String>::new());
    let requests = branches.fixture.ok(&["approvals"]);
    let requests = requests.as_array().unwrap();
    assert_eq!(requests.len(), 2, "{requests:?}");
    for branch in ["squashed", "rebased"] {
        let head = &branches.heads[branch];
        let named = (requests.iter())
            .any(|request| request.to_string().contains(&format!("{branch} at {head}")));
        assert!(named, "{branch}: {requests:?}");
    }
    for request in requests {
        let number = request["selector"].as_str().unwrap();
        branches.fixture.ok(&["approvals", "--approve", number]);
    }
    let mut moved = branches.heads.clone();
    moved.insert("rebased", branches.heads["main"].clone());
    branches.respond_at(&moved, &[], &[]);
    let again = branches.delete_as("topic", &["squashed", "rebased"]);
    assert_eq!(again.status.code(), Some(2), "{}", printed(&again));
    assert_eq!(branches.deleted(), Vec::<String>::new());
    branches.respond(&[], &[]);
    std::fs::write(
        branches.fixture.root.path().join(".netrc"),
        "machine 127.0.0.1 login netrc password usernetrc\n",
    )
    .unwrap();
    let deleted = branches.delete_as("topic", &["squashed", "rebased"]);
    assert!(deleted.status.success(), "{}", printed(&deleted));
    let agent = |branch: &str| (branch.to_owned(), "token:agenttoken".to_owned());
    assert_eq!(branches.deletions(), [agent("squashed"), agent("rebased")]);
}

#[test]
fn an_agent_deletes_an_active_spaces_branch_only_within_its_scope() {
    let mut branches = Branches::new("[permissions]\npush = 'direct'\n");
    let topic = branches.fixture.id("topic");
    let repo = branches.fixture.repo.to_str().unwrap().to_owned();
    let created = ["create", &repo, "--branch", "child", "--parent", &topic];
    let child = branches.fixture.ok(&created);
    let child = PathBuf::from(child["path"].as_str().unwrap());
    commit(&child, "e");
    branches.heads.insert("child", head(&child));
    for name in ["other", "finished"] {
        branches.fixture.ok(&["create", &repo, "--branch", name]);
        let path =
            branches.fixture.ok(&["status", &branches.fixture.id(name)])["workspace"]["path"]
                .as_str()
                .unwrap()
                .to_owned();
        commit(std::path::Path::new(&path), name);
        branches
            .heads
            .insert(name, head(std::path::Path::new(&path)));
    }
    branches
        .fixture
        .ok(&["done", &branches.fixture.id("finished")]);
    branches.publish();
    branches.respond(&[], &[]);

    let elsewhere = branches.delete_as("topic", &["child", "other", "--force"]);
    assert!(!elsewhere.status.success(), "{}", printed(&elsewhere));
    let stderr = String::from_utf8_lossy(&elsewhere.stderr);
    assert!(
        stderr.contains("other: ") && !stderr.contains("child: "),
        "{stderr}"
    );
    assert_eq!(branches.deleted(), Vec::<String>::new());

    let mut pushed = branches.heads.clone();
    pushed.insert("other", branches.heads["main"].clone());
    branches.respond_at(&pushed, &[], &[]);
    let behind = branches.delete_as("topic", &["other"]);
    assert!(!behind.status.success(), "{}", printed(&behind));
    assert_eq!(branches.deleted(), Vec::<String>::new());
    branches.respond(&[], &[]);

    let unforced = branches.delete_as("topic", &["topic"]);
    assert!(!unforced.status.success(), "{}", printed(&unforced));
    let deleted = branches.delete_as("topic", &["topic", "child", "finished", "--force"]);
    assert!(deleted.status.success(), "{}", printed(&deleted));
    assert_eq!(branches.deleted(), ["topic", "child", "finished"]);
}

#[test]
fn a_chat_deletes_branches_of_its_repository_as_its_agent_account() {
    let branches = Branches::new(&format!(
        "[permissions]\npush = 'direct'\n{}",
        super::AGENT_TOKEN
    ));
    let fixture = &branches.fixture;
    let (mut agent, chat) = fixture.run_chat("planning", &[]);
    let scope = fixture.request(json!({"issue_scope": {"space": chat}}));
    let token = scope["data"].as_str().unwrap().to_owned();
    branches.respond(&[], &[]);
    let output = fixture.output(
        fixture
            .command()
            .current_dir(&fixture.repo)
            .env("SHOAL_SPACE", &chat)
            .env("SHOAL_SCOPE_TOKEN", &token)
            .args(["--json", "branch", "delete", "squashed"]),
    );
    agent.kill().unwrap();
    agent.wait().unwrap();
    assert!(output.status.success(), "{}", printed(&output));
    assert_eq!(
        branches.deletions(),
        [("squashed".to_owned(), "token:agenttoken".to_owned())]
    );
}
