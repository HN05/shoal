//! Each public method sends the daemon request whose coverage names it.
use shoal_protocol::protocol::{self, Body, ErrorCode, Method as DaemonRequest, Response};
use tokio::{net::UnixListener, sync::mpsc};

use super::*;
use crate::{
    coverage::{self, Coverage},
    declaration::{Declaration, Visit},
};

/// Parameters each method that calls a `shoal-client` operation accepts.
fn params(method: &str) -> Value {
    match method {
        "shoal/spaces/list" | "shoal/agents/list" | "shoal/threads/inbox" => json!({}),
        "shoal/spaces/status" | "shoal/agents/interrupt" => json!({"space": "s1"}),
        "shoal/spaces/resolve" => json!({"selector": "s1"}),
        "shoal/spaces/resolve_set" => json!({"selectors": ["s"]}),
        "shoal/spaces/resolve_current" => json!({"current": "s."}),
        "shoal/spaces/set" => json!({"priority": 60, "space": "s1"}),
        "shoal/spaces/reparent" => json!({"space": "s1", "parent": "s0"}),
        "shoal/worktrees/read" | "shoal/worktrees/write" | "shoal/worktrees/release" => {
            json!({"worktree": "w1", "space": "s1"})
        }
        "shoal/worktrees/list" => json!({}),
        "shoal/worktrees/remove" => json!({"worktree": "w1"}),
        "shoal/checkpoints/take" | "shoal/checkpoints/list" => json!({"workspace": "s1"}),
        "shoal/checkpoints/restore" => json!({"checkpoint": "1", "workspace": "s1"}),
        "shoal/machines/pause" | "shoal/machines/unpause" | "shoal/machines/keep_awake_level" => {
            json!({})
        }
        "shoal/machines/caffeinate" => json!({"level": "work"}),
        "shoal/diffs/base" | "shoal/diffs/conflicts" => json!({"workspace": "s1"}),
        "shoal/agents/running"
        | "shoal/agents/session"
        | "shoal/agents/restart"
        | "shoal/agents/cancel_restart"
        | "shoal/agents/resume" => json!({"space": "s1"}),
        "shoal/spaces/removed" => json!({}),
        "shoal/spaces/removed_space" => json!({"space": "4f0d5c38-0000-4000-8000-000000000001"}),
        "shoal/log/read" => json!({"space": "s1"}),
        "shoal/spaces/stop_targets" => json!({}),
        "shoal/spaces/check_stop" | "shoal/spaces/stop" => json!({"space": "s1"}),
        "shoal/spaces/stop_processes" => json!({"selection": "leftovers", "space": "s1"}),
        "shoal/spaces/plan_removal" => json!({"space": "s1"}),
        "shoal/spaces/remove" => json!({"plan": {
            "space": "4f0d5c38-0000-4000-8000-000000000001",
            "confirmed": {"files": false, "files_restorable": false, "children": []},
        }}),
        "shoal/threads/list" | "shoal/edits/list" | "shoal/approvals/list" => {
            json!({"space": "s1"})
        }
        "shoal/threads/show" => json!({"thread": "s1/t1"}),
        "shoal/threads/open" => json!({"name": "Question", "body": "Why?", "to": "s1"}),
        "shoal/threads/post" => json!({"thread": "s1/t1", "text": "Because."}),
        "shoal/threads/resolve" => json!({"thread": "s1/t1", "outcome": "answered"}),
        "shoal/threads/await_post" => json!({"thread": "s1/t1", "after": "1"}),
        "shoal/threads/reopen" => json!({"thread": "s1/t1"}),
        "shoal/threads/forward" => json!({"thread": "s1/t1", "to": "s2"}),
        "shoal/threads/invite" => json!({"thread": "s1/t1", "spaces": ["s2"]}),
        "shoal/threads/link" | "shoal/threads/unlink" | "shoal/threads/switch" => {
            json!({"thread": "s1/t1", "space": "s2"})
        }
        "shoal/threads/current" => json!({"space": "s1"}),
        "shoal/threads/add_edits" | "shoal/threads/remove_edits" => {
            json!({"thread": "s1/t1", "edits": ["1.2"]})
        }
        "shoal/edits/diffs" => json!({"space": "s1"}),
        "shoal/edits/claim" | "shoal/edits/unclaim" => json!({"edits": ["1.2"]}),
        "shoal/approvals/show"
        | "shoal/approvals/approve"
        | "shoal/approvals/deny"
        | "shoal/approvals/withdraw" => json!({"request": "s1/ap1"}),
        "shoal/approvals/escalate" => json!({"request": "s1/ap1", "space": "s1"}),
        "shoal/subscriptions/subscribe" => json!({"topics": ["spaces"]}),
        "shoal/alerts/list" | "shoal/alerts/clear" => json!({}),
        "shoal/alerts/send" => json!({"text": "Done.", "to": {"kind": "space", "space": "s1"}}),
        "shoal/alerts/withdraw" => json!({"alert": "7"}),
        "shoal/progress/show" | "shoal/assignments/done" | "shoal/assignments/undo_done" => {
            json!({"space": "s1"})
        }
        "shoal/progress/set_status" => json!({"status": "Testing", "space": "s1"}),
        "shoal/progress/set_steps" => {
            json!({"steps": [{"name": "Test", "state": "pending"}], "space": "s1"})
        }
        "shoal/progress/add_blocker" => {
            json!({"blocker": "s2", "reason": "Waits", "space": "s1"})
        }
        "shoal/progress/remove_blocker" => json!({"blocker": "s2", "space": "s1"}),
        "shoal/assignments/ready" => json!({"space": "s1"}),
        "shoal/assignments/unready" => {
            json!({"space": "s1", "items": {"kind": "every", "of": "pr"}})
        }
        "shoal/items/link" => {
            json!({"item": "https://example.com/o/r/pull/1", "relation": "related", "space": "s1"})
        }
        "shoal/items/unlink" => json!({"relation": "related", "space": "s1"}),
        "shoal/items/list" => json!({"kind": "issue", "space": "s1"}),
        "shoal/items/close"
        | "shoal/items/reopen"
        | "shoal/issues/edit_blockers"
        | "shoal/issues/edit_sub_issues" => {
            json!({"item": "https://example.com/o/r/issues/1", "space": "s1"})
        }
        "shoal/items/edit" => {
            json!({"item": "https://example.com/o/r/issues/1", "title": "Bug", "space": "s1"})
        }
        "shoal/items/react" => {
            json!({"item": "https://example.com/o/r/issues/1", "reaction": "+1", "space": "s1"})
        }
        "shoal/issues/open" => json!({"title": "Bug", "space": "s1"}),
        "shoal/prs/open" => json!({"workspace": "s1"}),
        "shoal/prs/revert" => json!({"pr": "https://example.com/o/r/pull/1", "space": "s1"}),
        "shoal/prs/review" | "shoal/prs/reviewers" => {
            json!({"item": "https://example.com/o/r/pull/1", "space": "s1"})
        }
        "shoal/prs/update" => {
            json!({"item": "https://example.com/o/r/pull/1", "method": "rebase", "space": "s1"})
        }
        "shoal/leases/acquire_port"
        | "shoal/leases/release_port"
        | "shoal/leases/acquire_secret"
        | "shoal/leases/release_secret" => {
            json!({"name": "web", "space": "s1"})
        }
        "shoal/leases/acquire_resource" | "shoal/leases/release_resource" => {
            json!({"pool": "devices", "space": "s1"})
        }
        "shoal/leases/ports"
        | "shoal/leases/port_catalog"
        | "shoal/leases/resources"
        | "shoal/leases/resource_catalog"
        | "shoal/leases/acquire_simulator"
        | "shoal/leases/release_simulator"
        | "shoal/leases/simulators"
        | "shoal/leases/simulator_devices"
        | "shoal/leases/simulator_catalog"
        | "shoal/leases/simulator_history"
        | "shoal/leases/acquire_containers"
        | "shoal/leases/release_containers"
        | "shoal/leases/containers"
        | "shoal/leases/container_catalog"
        | "shoal/leases/secret_catalog" => json!({"space": "s1"}),
        "shoal/ci/list" | "shoal/ci/start" | "shoal/ci/approve" => json!({"space": "s1"}),
        "shoal/ci/act_on_run" => json!({"run": "ci7", "action": "rerun", "space": "s1"}),
        "shoal/ci/act_on_checks" => json!({"action": "cancel", "space": "s1"}),
        "shoal/reviews/list" | "shoal/reviews/show" | "shoal/reviews/await" => {
            json!({"space": "s1"})
        }
        "shoal/reviews/pending" => json!({}),
        "shoal/reviews/request" | "shoal/reviews/submit" | "shoal/reviews/cancel" => {
            json!({"space": "s1"})
        }
        "shoal/reviews/publish" => json!({"space": "s1"}),
        "shoal/reviews/vouch" => json!({"review": "s1/review2"}),
        "shoal/files/list" | "shoal/files/remove" => json!({"space": "s1"}),
        "shoal/files/add" => json!({"files": [], "space": "s1"}),
        "shoal/files/add_from" => json!({"from": "s2", "space": "s1"}),
        "shoal/files/copy" => json!({"space": "s1", "directory": "/tmp"}),
        "shoal/labels/list" | "shoal/forge/capabilities" | "shoal/forge/reactions" => {
            json!({"space": "s1"})
        }
        "shoal/labels/create" | "shoal/labels/plan_deletion" => {
            json!({"name": "bug", "space": "s1"})
        }
        "shoal/labels/edit" => json!({"label": "bug", "description": "Broken", "space": "s1"}),
        "shoal/labels/delete" => json!({"plan": deletion_plan(), "space": "s1"}),
        "shoal/forge/api" => json!({"path": "repos/team/repo", "space": "s1"}),
        "shoal/forge/download" => {
            let url = "https://example.com/attachments/1";
            json!({"url": url, "output": "/tmp/shot.png", "space": "s1"})
        }
        "shoal/threads/react" => json!({"thread": "s1/t1", "post": 1, "reaction": "+1"}),
        "shoal/threads/hold" | "shoal/threads/release" => json!({"thread": "s1/t1"}),
        "shoal/sleep/set" => json!({"mode": {"kind": "turn"}, "space": "s1"}),
        "shoal/demos/list" | "shoal/demos/configured" => json!({"space": "s1"}),
        "shoal/demos/start" => json!({"name": "web", "queue": true, "space": "s1"}),
        "shoal/demos/screen" => json!({"name": "web", "lines": 20, "space": "s1"}),
        "shoal/demos/send_keys" => json!({"name": "web", "keys": "q", "space": "s1"}),
        "shoal/demos/stop" => json!({"name": "web", "space": "s1"}),
        "shoal/branches/list" | "shoal/branches/plan_merged_deletion" => json!({"space": "s1"}),
        "shoal/branches/delete_merged" => json!({"plan": [], "space": "s1"}),
        "shoal/branches/delete" => json!({"branches": ["old"], "space": "s1"}),
        "shoal/branches/create" => json!({"name": "next", "workspace": "s1"}),
        "shoal/branches/rename" => json!({"name": "next", "workspace": "s1"}),
        "shoal/branches/base" | "shoal/branches/clear_base" => json!({"workspace": "s1"}),
        "shoal/branches/set_base" => json!({"base": "web", "workspace": "s1"}),
        "shoal/network/members"
        | "shoal/network/pair"
        | "shoal/network/leave"
        | "shoal/network/devices"
        | "shoal/network/revoke_all_devices" => json!({}),
        "shoal/network/join" => json!({"via": {"command": ["ssh", "hub", "shoal", "relay"]}}),
        "shoal/network/rename" => json!({"member": "laptop", "name": "desk"}),
        "shoal/network/revoke" => json!({"target": "laptop"}),
        "shoal/config/show" => json!({"global": true}),
        "shoal/config/reload" => json!({}),
        "shoal/config/commands" | "shoal/config/files" | "shoal/config/installed_agents" => {
            json!({"global": true})
        }
        "shoal/config/command" => json!({"name": "test", "global": true}),
        "shoal/config/agent_abilities" => json!({"agent": "claude", "space": "s1"}),
        "shoal/permissions/held" => json!({}),
        "shoal/daemon/status" | "shoal/daemon/slow_units" | "shoal/daemon/records" => json!({}),
        "shoal/daemon/change_log" => json!({"after": 3, "space": "s1"}),
        "shoal/repositories/failing_syncs" => json!({}),
        "shoal/repositories/worktree_owner" => json!({"path": "/tmp/elsewhere"}),
        "shoal/branches/kept" => json!({}),
        "shoal/branches/delete_kept" => json!({"plan": [{
            "repository_id": "4f0d5c38-0000-4000-8000-000000000002",
            "branch": "topic",
            "head": "0123456789abcdef0123456789abcdef01234567",
        }]}),
        "shoal/repositories/config" => json!({"repository": "r1"}),
        "shoal/repositories/edit_config" => {
            json!({"changes": [{"key": "agent", "value": "codex"}], "repository": "r1"})
        }
        "shoal/repositories/list" => json!({}),
        "shoal/repositories/add" => json!({"source": "https://example.com/team/web"}),
        "shoal/repositories/rename" => json!({"name": "web", "repository": "r1"}),
        "shoal/repositories/share" | "shoal/repositories/unshare" | "shoal/repositories/sync" => {
            json!({"repository": "r1"})
        }
        "shoal/skills/list" => json!({}),
        "shoal/skills/add" => json!({"path": "/tmp/notes/SKILL.md", "source": "team"}),
        "shoal/skills/remove" => json!({"name": "notes", "source": "team"}),
        "shoal/views/rows" => json!({"paths": ["s1/progress"], "space": "s1"}),
        "shoal/views/overview" => json!({"selector": "s1", "space": "s1"}),
        "shoal/views/read_section" => {
            json!({"selector": "s1", "section": "progress", "space": "s1"})
        }
        "shoal/views/labels" => json!({"target": "s1", "space": "s1"}),
        "shoal/items/view" => json!({
            "items": {"kind": "one", "item": "https://example.com/o/r/issues/1"},
            "space": "s1",
        }),
        "shoal/prs/review_thread" => {
            json!({"item": "https://example.com/o/r/pull/1", "post": 1, "space": "s1"})
        }
        "shoal/ci/run" | "shoal/ci/jobs" => json!({"run": "ci7", "space": "s1"}),
        "shoal/ci/job_log" => json!({"run": "ci7", "job": {"name": "build"}, "space": "s1"}),
        "shoal/ci/check_log" => {
            json!({"check": "build", "pr": "https://example.com/o/r/pull/1", "space": "s1"})
        }
        "shoal/triggers/list" => json!({"space": "s1"}),
        "shoal/triggers/pause" | "shoal/triggers/resume" => {
            json!({"name": "nightly", "space": "s1"})
        }
        "shoal/triggers/run" => {
            let headers = json!({"X-Event": "push"});
            json!({"name": "hook", "body": "{}", "headers": headers, "space": "s1"})
        }
        _ => panic!("give {method} parameters here"),
    }
}

/// The plan of the deletion of a label no open issue or PR carries.
fn deletion_plan() -> Value {
    let label = json!({
        "name": "bug", "description": "", "color": "#d73a4a",
        "exclusive": false, "source": "repository",
    });
    json!({"label": {"id": 7, "label": label}, "uses": {"open_issues": 0, "open_prs": 0}})
}

#[derive(Default)]
struct Clients(Vec<&'static str>);

impl Visit for Clients {
    fn declared<M: Declaration>(&mut self) {
        if M::CLIENT.is_some() {
            self.0.push(M::NAME);
        }
    }
}

/// Refuse every request on `listener`, sending each to `sent`.
async fn refuse(listener: UnixListener, sent: mpsc::UnboundedSender<DaemonRequest>) {
    while let Ok((mut stream, _)) = listener.accept().await {
        let sent = sent.clone();
        tokio::spawn(async move {
            while let Ok(request) = protocol::read::<protocol::Request>(&mut stream).await {
                let _ = sent.send(request.method);
                let refused = Body::error(ErrorCode::NotFound, "recorded");
                let response = Response::new(request.id, refused);
                if protocol::write(&mut stream, &response).await.is_err() {
                    break;
                }
            }
        });
    }
}

fn exposes(request: &DaemonRequest, method: &str) -> bool {
    matches!(coverage::of(request), Coverage::Exposed(methods) if methods.contains(&method))
}

#[tokio::test]
async fn each_method_sends_a_request_whose_coverage_names_it() {
    let root = tempfile::tempdir_in("/tmp").unwrap();
    let paths = Paths::for_test(root.path());
    paths.prepare().unwrap();
    let listener = UnixListener::bind(&paths.socket).unwrap();
    let (sent, mut received) = mpsc::unbounded_channel();
    tokio::spawn(refuse(listener, sent));
    let mut client = Client::connect(Connector { paths, scope: None });
    client.initialize().await;
    let mut methods = Clients::default();
    crate::methods::each(&mut methods);

    let mut unsent = Vec::new();
    for method in methods.0 {
        // The stand-in daemon refuses each request alike, which no method
        // need declare.
        let id = client.request(method, params(method)).await;
        let response = client.response(id).await;
        let requests: Vec<DaemonRequest> =
            std::iter::from_fn(|| received.try_recv().ok()).collect();
        if !requests.iter().any(|request| exposes(request, method)) {
            let names: Vec<String> = requests.iter().map(DaemonRequest::name).collect();
            unsent.push(format!("{method} sent {names:?}: {response}"));
        }
    }

    assert!(unsent.is_empty(), "{unsent:#?}");
}
