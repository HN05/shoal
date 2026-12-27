//! A Forgejo for `team/repo` that keeps its PRs, labels, comments, commit
//! statuses and failed Actions jobs in memory, and serves the bare
//! repository `remote.git` through `git http-backend`.
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Write as _,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, Mutex},
};

use serde_json::{Value, json};
use shoal_forge::test_support::{Received, Reply, Server};

/// The user's login, whose token is `user`; the agent's token logs in as
/// [`AGENT`].
pub(super) const USER: &str = "kim";
pub(super) const AGENT: &str = "bot";

#[derive(Debug, Clone)]
pub(super) struct Pull {
    pub(super) title: String,
    pub(super) branch: String,
    pub(super) base: String,
    pub(super) head: String,
    pub(super) state: &'static str,
    pub(super) merge_commit: Option<String>,
    pub(super) labels: Vec<String>,
    /// The PR's timeline: pushes and label events, oldest first.
    pub(super) events: Vec<Value>,
}

#[derive(Default)]
pub(super) struct State {
    pub(super) pulls: BTreeMap<u64, Pull>,
    /// Each commit's statuses: context, state and link.
    pub(super) statuses: BTreeMap<String, Vec<(String, String, String)>>,
    pub(super) comments: Vec<(u64, String)>,
    /// The failed Actions runs by number, each with one job.
    pub(super) runs: BTreeMap<u64, FailedRun>,
    /// The Actions runs on the queue branch by number, each with one job.
    pub(super) queue_runs: BTreeMap<u64, QueueRun>,
    /// Whether the repository disallows marking a PR merged by hand, as
    /// its `allow_manual_merge` setting says.
    pub(super) refuses_marks: bool,
    /// Whether listing the Actions runs of a branch fails.
    pub(super) refuses_run_lists: bool,
    /// A token whose API requests the forge fails, as a machine's broken
    /// login meets.
    pub(super) failing_token: Option<&'static str>,
    /// The PRs whose own API requests, such as their reads and timelines,
    /// the forge answers as not found, as for a PR deleted on the forge,
    /// while its lists still name them.
    pub(super) failing_pulls: BTreeSet<u64>,
}

/// An Actions run whose one job failed.
#[derive(Debug, Clone)]
pub(super) struct FailedRun {
    pub(super) commit: String,
    pub(super) step: String,
    pub(super) log: String,
}

/// An Actions run a push to the queue branch started.
#[derive(Debug, Clone)]
pub(super) struct QueueRun {
    pub(super) commit: String,
    pub(super) status: &'static str,
}

pub(super) type Shared = Arc<Mutex<State>>;

pub(super) fn start(remote: PathBuf, state: Shared) -> Server {
    Server::start(move |request| {
        let path = request.line.split_once(' ').map_or("", |(_, path)| path);
        if let Some(rest) = git_path(path) {
            return git(&remote, request, &rest);
        }
        let mut state = state.lock().unwrap();
        let authorization = request.header("Authorization").unwrap_or_default();
        if (state.failing_token).is_some_and(|token| authorization.ends_with(token)) {
            return (500, Vec::new(), br#"{"message": "Broken"}"#.to_vec());
        }
        if pull_of(path).is_some_and(|pr| state.failing_pulls.contains(&pr)) {
            return (404, Vec::new(), br#"{"message": "Not Found"}"#.to_vec());
        }
        api(&mut state, request).unwrap_or((
            404,
            Vec::new(),
            br#"{"message": "Not Found"}"#.to_vec(),
        ))
    })
}

/// The PR an API request is about, such as its read or its timeline.
fn pull_of(path: &str) -> Option<u64> {
    let (path, _) = path.split_once('?').unwrap_or((path, ""));
    let rest = path.strip_prefix("/api/v1/repos/team/repo/")?;
    let mut parts = rest.split('/');
    let kind = parts.next()?;
    (kind == "pulls" || kind == "issues").then_some(())?;
    parts.next()?.parse().ok()
}

/// The path below the repository for a Git request, whether the client
/// names the repository with `.git` or without.
fn git_path(path: &str) -> Option<String> {
    let rest =
        (path.strip_prefix("/team/repo.git/")).or_else(|| path.strip_prefix("/team/repo/"))?;
    let git = ["info/refs", "git-upload-pack", "git-receive-pack"];
    git.iter()
        .any(|part| rest.starts_with(part))
        .then(|| rest.to_owned())
}

fn git(remote: &Path, request: &Received, rest: &str) -> Reply {
    let (method, _) = request.line.split_once(' ').unwrap();
    let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
    let root = remote.parent().unwrap();
    let name = remote.file_name().unwrap().to_str().unwrap();
    let mut backend = Command::new("git");
    backend
        .args(["http-backend"])
        .env("GIT_PROJECT_ROOT", root)
        .env("GIT_HTTP_EXPORT_ALL", "1")
        .env("REMOTE_USER", USER)
        .env("REQUEST_METHOD", method)
        .env("PATH_INFO", format!("/{name}/{path}"))
        .env("QUERY_STRING", query)
        .env(
            "CONTENT_TYPE",
            request.header("Content-Type").unwrap_or_default(),
        )
        .env("CONTENT_LENGTH", request.raw.len().to_string())
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped());
    if let Some(encoding) = request.header("Content-Encoding") {
        backend.env("HTTP_CONTENT_ENCODING", encoding);
    }
    if let Some(protocol) = request.header("Git-Protocol") {
        backend.env("GIT_PROTOCOL", protocol);
    }
    let mut child = backend.spawn().unwrap();
    child.stdin.take().unwrap().write_all(&request.raw).unwrap();
    let output = child.wait_with_output().unwrap();
    cgi_reply(&output.stdout)
}

fn cgi_reply(output: &[u8]) -> Reply {
    let split = (output.windows(4).position(|window| window == b"\r\n\r\n"))
        .map(|at| (at, 4))
        .or_else(|| {
            output
                .windows(2)
                .position(|window| window == b"\n\n")
                .map(|at| (at, 2))
        })
        .unwrap();
    let head = String::from_utf8_lossy(&output[..split.0]);
    let mut status = 200;
    let mut headers = Vec::new();
    for line in head.lines() {
        match line.strip_prefix("Status: ") {
            Some(value) => status = value[..3].parse().unwrap(),
            None => headers.push(line.to_owned()),
        }
    }
    (status, headers, output[split.0 + split.1..].to_vec())
}

fn api(state: &mut State, request: &Received) -> Option<Reply> {
    let (method, path) = request.line.split_once(' ')?;
    let (path, query) = path.split_once('?').unwrap_or((path, ""));
    let page = (query.split('&'))
        .find_map(|pair| pair.strip_prefix("page="))
        .map_or(1, |page| page.parse().unwrap_or(1));
    let agent = request
        .header("authorization")
        .is_some_and(|value| value.contains("agent"));
    if let Some(job) = (path.strip_prefix("/api/v1/repos/team/repo/actions/jobs/"))
        .and_then(|rest| rest.strip_suffix("/logs"))
    {
        let run = state.runs.get(&job.parse().ok()?)?;
        return Some((200, Vec::new(), run.log.clone().into_bytes()));
    }
    let body = match (method, path.strip_prefix("/api/v1")?) {
        ("GET", "/user") => json!({"login": if agent { AGENT } else { USER }, "id": 1}),
        ("GET", "/repos/team/repo") => json!({
            "full_name": "team/repo", "default_branch": "main", "has_issues": true,
            "default_delete_branch_after_merge": true,
            "default_merge_style": "rebase",
            "internal_tracker": {"enable_issue_dependencies": false},
        }),
        ("GET", "/repos/team/repo/issues") if page > 1 => json!([]),
        ("GET", "/repos/team/repo/issues") => {
            let label = (query.split('&')).find_map(|pair| pair.strip_prefix("labels="));
            let wanted = (query.split('&')).find_map(|pair| pair.strip_prefix("state="));
            let listed: Vec<Value> = (state.pulls.iter())
                .filter(|(_, pull)| wanted.unwrap_or("open") == pull.state)
                .filter(|(_, pull)| {
                    label.is_none_or(|label| pull.labels.iter().any(|name| name == label))
                })
                .map(|(number, _)| json!({"number": number, "pull_request": {}}))
                .collect();
            json!(listed)
        }
        ("GET", "/repos/team/repo/pulls") if page > 1 => json!([]),
        ("GET", "/repos/team/repo/pulls") => {
            let open = (state.pulls.iter()).filter(|(_, pull)| pull.state == "open");
            let listed: Vec<Value> = open
                .map(|(number, pull)| pull_json(&number.to_string(), pull))
                .collect();
            json!(listed)
        }
        ("POST", path) if path.ends_with("/merge") && state.refuses_marks => {
            let refusal = json!({"message": "manually-merged is not allowed an allowed merge \
                style for this repository"});
            return Some((405, Vec::new(), refusal.to_string().into()));
        }
        ("GET", "/repos/team/repo/actions/runs")
            if state.refuses_run_lists && query.contains("ref=") =>
        {
            let refusal = json!({"message": "the runs are unavailable"});
            return Some((403, Vec::new(), refusal.to_string().into()));
        }
        (method, path) => item(
            state,
            method,
            path.strip_prefix("/repos/team/repo/")?,
            (page, query),
            request,
        )?,
    };
    Some((200, Vec::new(), body.to_string().into()))
}

fn item(
    state: &mut State,
    method: &str,
    path: &str,
    (page, query): (u64, &str),
    request: &Received,
) -> Option<Value> {
    let parts: Vec<&str> = path.split('/').collect();
    Some(match (method, parts.as_slice()) {
        ("GET", ["commits", _, "statuses"] | ["issues", _, "comments"]) if page > 1 => json!([]),
        ("GET", ["commits", commit, "statuses"]) => {
            let statuses = (state.statuses.get(*commit).into_iter().flatten())
                .map(|(context, status, target)| status_json(context, status, target));
            json!(statuses.collect::<Vec<_>>())
        }
        ("GET", ["issues", number, "comments"]) => {
            let number: u64 = number.parse().ok()?;
            let comments = (state.comments.iter().enumerate())
                .filter(|(_, (on, _))| *on == number)
                .map(|(index, (_, text))| {
                    json!({"id": index + 1, "body": text, "user": {"login": USER},
                        "updated_at": "2026-12-20T11:00:00Z"})
                });
            json!(comments.collect::<Vec<_>>())
        }
        ("GET", ["actions", "runs"])
            if query.contains("ref=refs%2Fheads%2Fshoal%2Fqueue%2Fmain") =>
        {
            let runs = (state.queue_runs.iter().rev()).map(|(number, run)| {
                json!({"id": number, "index_in_repo": number, "prettyref": "shoal/queue/main",
                    "workflow_id": "ci.yml", "commit_sha": run.commit, "status": run.status})
            });
            json!({"workflow_runs": runs.collect::<Vec<_>>()})
        }
        ("POST", ["actions", "runs", number, "cancel"]) => {
            let number: u64 = number.parse().ok()?;
            let run = state.queue_runs.get_mut(&number)?;
            run.status = "cancelled";
            let target = format!("/team/repo/actions/runs/{number}/jobs/0");
            let status = ("ci / test".to_owned(), "cancelled".to_owned(), target);
            state.statuses.insert(run.commit.clone(), vec![status]);
            json!({})
        }
        ("GET", ["actions", "runs"]) => {
            let number: u64 = (query.split('&'))
                .find_map(|pair| pair.strip_prefix("run_number="))?
                .parse()
                .ok()?;
            let run = state.runs.get(&number)?;
            json!({"workflow_runs": [{"id": number, "index_in_repo": number,
                "commit_sha": run.commit}]})
        }
        ("GET", ["actions", "runs", run, "jobs"]) => {
            let run: u64 = run.parse().ok()?;
            state.runs.get(&run)?;
            json!([{"id": run, "run_id": run, "status": "failure", "name": "test"}])
        }
        ("GET", ["actions", "jobs", job]) => {
            let run = state.runs.get(&job.parse().ok()?)?;
            json!({"steps": [{"name": run.step, "status": "failure"}]})
        }
        ("GET", ["commits", commit, "status"]) => {
            let statuses: Vec<Value> = (state.statuses.get(*commit).into_iter().flatten())
                .map(|(context, status, target)| status_json(context, status, target))
                .collect();
            json!({"total_count": statuses.len(), "statuses": statuses})
        }
        ("GET", ["pulls", number]) => pull_json(number, state.pulls.get(&number.parse().ok()?)?),
        ("GET", ["pulls", _, "reviews"]) => json!([]),
        ("GET", ["issues", _, "timeline"]) if page > 1 => json!([]),
        ("GET", ["issues", number, "timeline"]) => {
            json!(state.pulls.get(&number.parse().ok()?)?.events)
        }
        ("POST", ["issues", number, "comments"]) => {
            let body: Value = serde_json::from_str(&request.body).ok()?;
            let number = number.parse().ok()?;
            let text = body["body"].as_str()?.to_owned();
            state.comments.push((number, text.clone()));
            json!({"id": state.comments.len(), "body": text, "user": {"login": USER}})
        }
        ("PUT", ["issues", number, "labels"]) => {
            let body: Value = serde_json::from_str(&request.body).ok()?;
            let pull = state.pulls.get_mut(&number.parse().ok()?)?;
            let labels: Vec<String> = (body["labels"].as_array()?.iter())
                .filter_map(|label| Some(label.as_str()?.to_owned()))
                .collect();
            for removed in pull.labels.iter().filter(|label| !labels.contains(label)) {
                pull.events.push(label_event(removed, false, USER));
            }
            for added in labels.iter().filter(|label| !pull.labels.contains(label)) {
                pull.events.push(label_event(added, true, USER));
            }
            pull.labels = labels;
            json!(
                pull.labels
                    .iter()
                    .map(|name| json!({"name": name}))
                    .collect::<Vec<_>>()
            )
        }
        ("POST", ["pulls", number, "merge"]) => {
            let body: Value = serde_json::from_str(&request.body).ok()?;
            assert_eq!(body["Do"], "manually-merged", "{body}");
            let pull = state.pulls.get_mut(&number.parse().ok()?)?;
            pull.state = "closed";
            pull.merge_commit = Some(body["MergeCommitID"].as_str()?.to_owned());
            json!({})
        }
        _ => return None,
    })
}

/// Forgejo reports a cancelled job as failed, and only the description tells.
fn status_json(context: &str, status: &str, target: &str) -> Value {
    let (status, description) = match status {
        "cancelled" => ("failure", "Has been cancelled"),
        status => (status, ""),
    };
    json!({"context": context, "status": status, "description": description, "target_url": target})
}

fn pull_json(number: &str, pull: &Pull) -> Value {
    json!({
        "number": number.parse::<u64>().unwrap(), "title": pull.title, "body": "",
        "state": pull.state, "merged": pull.merge_commit.is_some(),
        "merge_commit_sha": pull.merge_commit,
        "html_url": format!("/team/repo/pulls/{number}"),
        "labels": pull.labels.iter().map(|name| json!({"name": name})).collect::<Vec<_>>(),
        "head": {"ref": pull.branch, "sha": pull.head, "repo": {"full_name": "team/repo"}},
        "base": {"ref": pull.base}, "mergeable": true, "assignees": [], "user": {"login": USER},
    })
}

pub(super) fn label_event(name: &str, added: bool, login: &str) -> Value {
    json!({"type": "label", "body": if added { "1" } else { "" }, "label": {"name": name},
        "user": {"login": login}, "created_at": "2026-12-20T10:00:00Z"})
}

pub(super) fn push_event(head: &str) -> Value {
    let body = json!({"is_force_push": false, "commit_ids": [head]}).to_string();
    json!({"type": "pull_push", "body": body, "user": {"login": USER},
        "created_at": "2026-12-20T09:00:00Z"})
}
