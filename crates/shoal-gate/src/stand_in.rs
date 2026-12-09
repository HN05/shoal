//! The service over stand-ins for the rest of the daemon, which the tests
//! of the gate build, with one workspace in a worktree of a real
//! repository.
use shoal_daemon_base::forge_access::ForgeAccess;
use shoal_daemon_base::operations::Operations;
use shoal_store::{Read, Write};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result};
use shoal_daemon_base::gates::Gates;
use shoal_protocol::alerts::AlertKind;
use shoal_protocol::approvals::{ApprovalRequest, DecisionStatus, GateStep};
use shoal_protocol::item_numbers::ItemNumber;
use shoal_protocol::paths::Paths;
use shoal_store::Store;
use shoal_store::test_support::seeds;
use tokio::sync::watch;

use crate::{
    Gate,
    config::{Config, Effective, repo::ConfigLayers},
    daemon::{
        Alerts, Approvals, Daemon, Links, Notices, Permissions, Proposals, Queue, Repositories,
        Requests, Settings, Spaces, Worktrees,
    },
    model::{Repository, Workspace},
    shoal_dirs, test_support,
};

mod alerts;
mod approvals;
mod links;
mod notices;
mod permissions;
mod proposals;
mod queue;
mod repositories;
mod settings;
mod spaces;
mod worktrees;

/// The schemas beside core that the stores of the subsystem's tests keep.
pub(crate) const TESTED: shoal_store::Schemas = &[&crate::SCHEMA, &shoal_daemon_base::SCHEMA];

/// The service over the stand-ins of the fixture's records, with one
/// workspace.
pub(crate) struct Fixture {
    pub(crate) root: tempfile::TempDir,
    pub(crate) gate: Arc<Gate>,
    pub(crate) daemon: Arc<Recorded>,
    /// What the stand-ins record of the rest of the daemon.
    pub(crate) recorded: Recorded,
    pub(crate) requests: Arc<StandInRequests>,
    pub(crate) workspace: Workspace,
    pub(crate) repository: Repository,
}

impl Drop for Fixture {
    /// Delete the root with the read-only checkouts of the runs still
    /// running, which the temporary directory cannot delete on its own.
    fn drop(&mut self) {
        let _ = shoal_dirs::remove_dir_opening(self.root.path());
    }
}

impl Fixture {
    /// A workspace on the branch `fix-login` in `root` under the global
    /// `config`.
    pub(crate) async fn new(root: tempfile::TempDir, config: &str) -> Self {
        let path = test_support::repository(root.path(), "repo");
        let workspaces_dir = root.path().join("workspaces");
        let worktree = workspaces_dir.join("fix-login");
        let worktree_arg = worktree.to_str().unwrap();
        test_support::git(
            &path,
            &["worktree", "add", "-q", "-b", "fix-login", worktree_arg],
        );
        let repository = repository(path, workspaces_dir);
        let workspace = workspace(worktree);
        let store = store(root.path().join("state.sqlite3"), "workspace").await;
        let state = root.path().join("state");
        let paths = Paths {
            home: root.path().join("home"),
            config_home: root.path().join("home/.config"),
            socket: state.join("daemon.sock"),
            state,
        };
        let requests = Arc::new(StandInRequests::default());
        let gates = Arc::new(Gates::default());
        let global = test_support::global_config(config);
        let global = Arc::new(shoal_daemon_base::config_state::ConfigState::new(
            global,
            Default::default(),
        ));
        let forges = Arc::new(ForgeAccess::without_proxies(
            store.clone(),
            gates.clone(),
            global,
        ));
        let operations = Arc::new(Operations::new(paths.clone(), gates));
        let signals = Arc::new(shoal_daemon_base::signals::Signals::default());
        let claims = shoal_daemon_base::claims::Claims::new(store.clone(), signals);
        let gate = Gate::new(
            store,
            Default::default(),
            Arc::new(claims),
            forges,
            operations,
            requests.clone(),
            paths,
            Default::default(),
            Default::default(),
        );
        let recorded = Recorded(Arc::new(State {
            requests: requests.clone(),
            notified: Mutex::default(),
            announced: Mutex::default(),
            approve_fails: AtomicBool::new(false),
            space_gone: AtomicBool::new(false),
            config: Mutex::new(test_support::global_config(config)),
            repository: repository.clone(),
            workspace: workspace.clone(),
            stops: Mutex::default(),
            messages: Mutex::default(),
        }));
        Self {
            root,
            gate: Arc::new(gate),
            daemon: Arc::new(recorded.clone()),
            recorded,
            requests,
            workspace,
            repository,
        }
    }

    /// Run the gate on the requests it decides in the background.
    pub(crate) fn run_gate(&self) {
        let daemon: Arc<dyn Daemon> = self.daemon.clone();
        tokio::spawn(crate::run(self.gate.clone(), daemon));
    }
}

/// The registered repository at `path`, whose directory is `workspaces_dir`.
fn repository(path: PathBuf, workspaces_dir: PathBuf) -> Repository {
    Repository {
        id: "repo".into(),
        number: 1.into(),
        source: path.to_string_lossy().into_owned(),
        path,
        last_used: 1,
        name: None,
        workspaces_dir,
        contribution: false,
        shared_url: None,
    }
}

/// A ready workspace on `fix-login` with its worktree at `path`.
fn workspace(path: PathBuf) -> Workspace {
    serde_json::from_value(serde_json::json!({
        "id": "workspace",
        "number": 1,
        "name": "fix-login",
        "repository_id": "repo",
        "space_state": {"presence": {"state": "ready"}, "agent": {"state": "none"}, "work": {"blocked": false}, "retention": []},
        "started_at": 0, "workdir": {
            "kind": "worktree",
            "workspace": {"id": "workspace", "name": "fix-login", "branch": "fix-login"},
            "path": path,
        },
        "path": path,
        "branch": "fix-login",
        "state": "ready",
        "error": null,
        "checkout": {"state": "created", "base": {"commit": "abc", "reference": "refs/heads/main"},
                     "git_dir": "/admin"},
    }))
    .unwrap()
}

/// A migrated store at `path` with the workspace `id` of the repository
/// `repo` recorded, which the gate's records belong to.
pub(crate) async fn store(path: PathBuf, id: &'static str) -> Store {
    let store = shoal_store::test_support::unsynced_store_with(path, TESTED)
        .await
        .unwrap();
    store
        .write(move |tx| {
            let repository = shoal_protocol::test_support::repository("repo", "/repo".as_ref());
            seeds::repository(tx, &repository)?;
            let workspace =
                shoal_protocol::test_support::workspace(id, "repo", id, "/work".as_ref());
            seeds::workspace(tx, &workspace)?;
            Ok(())
        })
        .await
        .unwrap();
    store
}

/// What the fixture records of the rest of the daemon, as its workspace
/// sees it, which its own stand-ins read.
pub(crate) struct State {
    requests: Arc<StandInRequests>,
    /// What the user was told, by kind.
    pub(crate) notified: Mutex<Vec<(AlertKind, String)>>,
    /// The keys of the requests announced to whoever decides them.
    pub(crate) announced: Mutex<Vec<String>>,
    /// Whether approving a request fails, as when what it does cannot run.
    pub(crate) approve_fails: AtomicBool,
    /// Whether the workspace is gone, as a request that outlives it finds.
    pub(crate) space_gone: AtomicBool,
    config: Mutex<Config>,
    repository: Repository,
    workspace: Workspace,
    /// What takes back each admission a run holds, kept for as long as the
    /// fixture lives.
    stops: Mutex<Vec<Box<dyn FnOnce() + Send + Sync>>>,
    /// What the gate told the workspace's agents.
    pub(crate) messages: Mutex<Vec<String>>,
}

impl State {
    fn settings_now(&self) -> Result<Effective> {
        let config = self.config.lock().unwrap();
        config.resolve(&ConfigLayers::default())
    }
}

/// What the fixture records of the rest of the daemon, which stands in for
/// every interface the gate takes.
#[derive(Clone)]
pub(crate) struct Recorded(Arc<State>);

impl std::ops::Deref for Recorded {
    type Target = State;

    fn deref(&self) -> &State {
        &self.0
    }
}

impl Daemon for Recorded {
    fn spaces(&self) -> &dyn Spaces {
        self
    }

    fn worktrees(&self) -> &dyn Worktrees {
        self
    }

    fn repositories(&self) -> &dyn Repositories {
        self
    }

    fn settings(&self) -> &dyn Settings {
        self
    }

    fn queue(&self) -> &dyn Queue {
        self
    }

    fn alerts(&self) -> &dyn Alerts {
        self
    }

    fn links(&self) -> &dyn Links {
        self
    }

    fn permissions(&self) -> &dyn Permissions {
        self
    }

    fn notices(&self) -> &dyn Notices {
        self
    }

    fn approvals(&self) -> &dyn Approvals {
        self
    }

    fn proposals(&self) -> &dyn Proposals {
        self
    }
}

/// Approval requests in memory, in the order they were made.
pub(crate) struct StandInRequests {
    requests: Mutex<Vec<ApprovalRequest>>,
    /// Counts what changed a request or told someone of one.
    changes: watch::Sender<u64>,
}

impl Default for StandInRequests {
    fn default() -> Self {
        Self {
            requests: Mutex::default(),
            changes: watch::channel(0).0,
        }
    }
}

impl StandInRequests {
    /// Wait for the next change of a request, or a message or notice of
    /// one, after subscribing.
    pub(crate) fn changes(&self) -> watch::Receiver<u64> {
        self.changes.subscribe()
    }

    fn changed(&self) {
        self.changes.send_modify(|changes| *changes += 1);
    }

    /// Record `request` under a key and number of its own.
    pub(crate) fn add(&self, request: ApprovalRequest) -> ApprovalRequest {
        let mut requests = self.requests.lock().unwrap();
        let item = requests.len() as u32 + 1;
        let request = ApprovalRequest {
            key: format!("request-{item}"),
            number: ItemNumber {
                space: 1.into(),
                item,
            },
            ..request
        };
        requests.push(request.clone());
        request
    }

    /// The request stored under `key`.
    pub(crate) fn get(&self, key: &str) -> Option<ApprovalRequest> {
        let requests = self.requests.lock().unwrap();
        requests.iter().find(|request| request.key == key).cloned()
    }

    /// Apply `change` to the request stored under `key`.
    fn change(
        &self,
        key: &str,
        change: impl FnOnce(&mut ApprovalRequest) -> Result<()>,
    ) -> Result<ApprovalRequest> {
        let mut requests = self.requests.lock().unwrap();
        let request = (requests.iter_mut().find(|request| request.key == key))
            .context("the approval request no longer exists")?;
        change(request)?;
        let changed = request.clone();
        drop(requests);
        self.changed();
        Ok(changed)
    }

    /// Apply `change` to the request stored under `key` while the gate
    /// still decides it.
    fn with_gate(
        &self,
        key: &str,
        change: impl FnOnce(&mut ApprovalRequest),
    ) -> Result<ApprovalRequest> {
        self.change(key, |request| {
            anyhow::ensure!(
                request.status == DecisionStatus::Pending
                    && request.gate == Some(GateStep::Deciding),
                "approval request {} is no longer the gate's to decide",
                request.number.approval()
            );
            change(request);
            Ok(())
        })
    }

    fn pending_at(&self, step: GateStep) -> Vec<ApprovalRequest> {
        let requests = self.requests.lock().unwrap();
        (requests.iter())
            .filter(|request| request.status == DecisionStatus::Pending)
            .filter(|request| request.gate.as_ref() == Some(&step))
            .cloned()
            .collect()
    }
}

impl Requests for StandInRequests {
    fn request(&self, _read: &Read<'_>, key: &str) -> Result<Option<ApprovalRequest>> {
        Ok(self.get(key))
    }

    fn give(&self, _tx: &Write<'_>, key: &str) -> Result<bool> {
        let given = self.change(key, |request| {
            if request.status == DecisionStatus::Pending && request.gate.is_none() {
                request.gate = Some(GateStep::Deciding);
            }
            Ok(())
        })?;
        Ok(given.gate == Some(GateStep::Deciding))
    }

    fn deciding(&self, _read: &Read<'_>) -> Result<Vec<ApprovalRequest>> {
        Ok(self.pending_at(GateStep::Deciding))
    }

    fn stranded(&self, _read: &Read<'_>) -> Result<Vec<ApprovalRequest>> {
        Ok(self.pending_at(GateStep::Allowed))
    }

    fn allow(&self, _tx: &Write<'_>, key: &str) -> Result<ApprovalRequest> {
        self.with_gate(key, |request| request.gate = Some(GateStep::Allowed))
    }

    fn deny(&self, _tx: &Write<'_>, key: &str) -> Result<ApprovalRequest> {
        self.with_gate(key, |request| request.status = DecisionStatus::Denied)
    }

    fn escalate(
        &self,
        _tx: &Write<'_>,
        key: &str,
        reason: &str,
        rule: &str,
    ) -> Result<ApprovalRequest> {
        let (reason, rule) = (reason.to_owned(), rule.to_owned());
        let escalated = GateStep::Escalated { reason, rule };
        self.with_gate(key, |request| request.gate = Some(escalated))
    }

    fn unjudged(&self, _tx: &Write<'_>, key: &str, reason: &str) -> Result<ApprovalRequest> {
        let reason = reason.to_owned();
        let unjudged = GateStep::Unjudged { reason };
        self.with_gate(key, |request| request.gate = Some(unjudged))
    }

    fn unapplied(
        &self,
        _tx: &Write<'_>,
        key: &str,
        failure: &str,
    ) -> Result<Option<ApprovalRequest>> {
        let error = failure.to_owned();
        let changed = self.change(key, |request| {
            if request.status == DecisionStatus::Pending {
                request.gate = Some(GateStep::Unapplied { error });
            }
            Ok(())
        })?;
        Ok((changed.status == DecisionStatus::Pending).then_some(changed))
    }
}
