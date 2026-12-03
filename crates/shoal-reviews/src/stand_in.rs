//! The service over stand-ins for the rest of the daemon, which the tests
//! of reviews build, with one workspace in a worktree of a real repository.
//! Each interface is `Absent` unless the fixture's records stand in for it.
use shoal_daemon_base::forge_access::ForgeAccess;
use shoal_daemon_base::operations::Operations;
use shoal_store::Write;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result};
use rusqlite::Connection;
use shoal_daemon_base::{Absent, gates::Gates};
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_ids::space_ids::SpaceNumber;
use shoal_protocol::alerts::AlertKind;
use shoal_protocol::approvals::{ApprovalRequest, DecisionStatus, GateStep};
use shoal_protocol::code::{CodeAt, CodeRef, CodeState};
use shoal_protocol::item_numbers::ItemNumber;
use shoal_protocol::paths::Paths;
use shoal_protocol::reviews::{ReviewId, Severity};
use shoal_protocol::space_names::{SpaceName, SpaceSelector};
use shoal_protocol::threads::{
    Finding, Holder, NewPost, Outcome, Post, Resolution, Sender, Side, Thread, ThreadKind,
    ThreadSpace,
};
use shoal_protocol::time::UnixTime;
use shoal_store::Store;
use shoal_store::test_support::seeds;
use tokio::sync::watch;

use crate::{
    Reviews,
    config::{Config, Effective, repo::ConfigLayers},
    daemon::{
        Alerts, Approvals, AwaitedPost, Daemon, Environments, FindingCode, FindingThread, Forge,
        Links, LocalConfig, Machines, Messages, Notices, Permissions, Proposals, Queue, Records,
        Repositories, Requests, Settings, SpaceRecords, Spaces, ThreadRecords, Threads, Worktrees,
    },
    model::{Repository, Workspace},
    shoal_dirs::{self, Contents, ShoalDir},
    test_support,
};

mod alerts;
mod approvals;
mod environments;
mod links;
mod local_config;
mod messages;
mod notices;
mod permissions;
mod proposals;
mod queue;
mod repositories;
mod settings;
mod spaces;
mod threads;
mod worktrees;

/// The schemas beside core that the stores of the subsystem's tests keep.
pub(crate) const TESTED: shoal_store::Schemas = &[&crate::SCHEMA, &shoal_daemon_base::SCHEMA];

/// The service over the stand-ins of the fixture's records, with one
/// workspace.
pub(crate) struct Fixture {
    pub(crate) root: tempfile::TempDir,
    pub(crate) reviews: Arc<Reviews>,
    pub(crate) records: Arc<StandInRecords>,
    pub(crate) daemon: Arc<Supplied>,
    /// What the stand-ins record of the rest of the daemon.
    pub(crate) recorded: Recorded,
    pub(crate) requests: Arc<StandInRequests>,
    pub(crate) workspace: Workspace,
    pub(crate) repository: Repository,
    /// The repository's directory of review runs.
    pub(crate) runs: ShoalDir,
}

impl Drop for Fixture {
    /// Delete the root with the read-only checkouts of the reviews still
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
        let records = Arc::new(StandInRecords {
            workspace: "workspace",
            name: "fix-login",
            threads: Mutex::default(),
        });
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
        let operations = Arc::new(Operations::new(paths.clone(), gates.clone()));
        let signals = Arc::new(shoal_daemon_base::signals::Signals::default());
        let claims = shoal_daemon_base::claims::Claims::new(store.clone(), signals);
        let reviews = Reviews::new(
            store,
            gates,
            Default::default(),
            Arc::new(claims),
            forges,
            operations,
            records.clone(),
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
            recovered: watch::channel(false).0,
            holding: AtomicBool::new(false),
            admissions: watch::channel(Vec::new()).0,
            held: Mutex::default(),
            messages: Mutex::default(),
            notices: Mutex::default(),
            records: records.clone(),
            answered: watch::channel(Vec::new()).0,
            answer_fails: AtomicBool::new(false),
            threads_changed: Default::default(),
        }));
        Self {
            root,
            records,
            reviews: Arc::new(reviews),
            daemon: Arc::new(Supplied::recorded(&recorded)),
            recorded,
            requests,
            workspace,
            runs: ShoalDir::of(&repository, Contents::ReviewRuns),
            repository,
        }
    }

    /// Run queued reviews in the background.
    pub(crate) fn run_reviews(&self) {
        let daemon: Arc<dyn crate::daemon::Daemon> = self.daemon.clone();
        tokio::spawn(crate::run(self.reviews.clone(), daemon));
    }

    /// Run the gate on the requests it decides in the background.
    pub(crate) fn run_gate(&self) {
        let daemon: Arc<dyn crate::daemon::Daemon> = self.daemon.clone();
        tokio::spawn(crate::gate::run(self.reviews.clone(), daemon));
    }

    /// Make `config` the global config later operations read.
    pub(crate) fn configure(&self, config: &str) {
        *self.recorded.config.lock().unwrap() = test_support::global_config(config);
    }

    pub(crate) fn selector(&self) -> SpaceSelector {
        SpaceSelector::id(&self.workspace.id)
    }
}

/// The registered repository at `path`, whose directory is `workspaces_dir`.
fn repository(path: PathBuf, workspaces_dir: PathBuf) -> Repository {
    Repository {
        id: "repo".into(),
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
        "kind": "workspace",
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
/// `repo` recorded, which reviews belong to.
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
    /// What takes back each admission a run holds, as protection does.
    pub(crate) stops: Mutex<Vec<Box<dyn FnOnce() + Send + Sync>>>,
    /// Whether load recovered, which admits the runs protection stopped.
    pub(crate) recovered: watch::Sender<bool>,
    /// Whether every admission waits for load to recover, as one the
    /// queue holds back does.
    pub(crate) holding: AtomicBool,
    /// Whether each admission asked for waited for healthy readings, in
    /// the order they were asked for.
    pub(crate) admissions: watch::Sender<Vec<bool>>,
    /// The repositories of the admissions kept until a restart.
    pub(crate) held: Mutex<Vec<RepositoryId>>,
    /// The messages queued for the workspace's agents.
    pub(crate) messages: Mutex<Vec<String>>,
    /// What its coordinator was told.
    pub(crate) notices: Mutex<Vec<String>>,
    /// The records Shoal's posts go into.
    records: Arc<StandInRecords>,
    /// What Shoal posted for the reviewer's answers, by thread record.
    pub(crate) answered: watch::Sender<Vec<(i64, String)>>,
    /// Whether such a post fails, as in a thread too long for it.
    pub(crate) answer_fails: AtomicBool,
    /// How many times reviews told what waits for threads that theirs
    /// changed.
    pub(crate) threads_changed: std::sync::atomic::AtomicUsize,
}

impl State {
    fn settings_now(&self) -> Result<Effective> {
        let config = self.config.lock().unwrap();
        config.resolve(&ConfigLayers::default())
    }
}

/// What the fixture records of the rest of the daemon.
#[derive(Clone)]
pub(crate) struct Recorded(Arc<State>);

impl std::ops::Deref for Recorded {
    type Target = State;

    fn deref(&self) -> &State {
        &self.0
    }
}

/// One stand-in per interface reviews and the gate take of the rest of the
/// daemon.
pub(crate) struct Supplied {
    spaces: Box<dyn Spaces>,
    worktrees: Box<dyn Worktrees>,
    repositories: Box<dyn Repositories>,
    local_config: Box<dyn LocalConfig>,
    settings: Box<dyn Settings>,
    environments: Box<dyn Environments>,
    threads: Box<dyn Threads>,
    queue: Box<dyn Queue>,
    messages: Box<dyn Messages>,
    alerts: Box<dyn Alerts>,
    forge: Box<dyn Forge>,
    machines: Box<dyn Machines>,
    links: Box<dyn Links>,
    permissions: Box<dyn Permissions>,
    notices: Box<dyn Notices>,
    approvals: Box<dyn Approvals>,
    proposals: Box<dyn Proposals>,
}

impl Supplied {
    /// The fixture's records for every interface but the forge and the
    /// other machines, which are `Absent`.
    fn recorded(recorded: &Recorded) -> Self {
        Self {
            spaces: Box::new(recorded.clone()),
            worktrees: Box::new(recorded.clone()),
            repositories: Box::new(recorded.clone()),
            local_config: Box::new(recorded.clone()),
            settings: Box::new(recorded.clone()),
            environments: Box::new(recorded.clone()),
            threads: Box::new(recorded.clone()),
            queue: Box::new(recorded.clone()),
            messages: Box::new(recorded.clone()),
            alerts: Box::new(recorded.clone()),
            forge: Box::new(Absent),
            machines: Box::new(Absent),
            links: Box::new(recorded.clone()),
            permissions: Box::new(recorded.clone()),
            notices: Box::new(recorded.clone()),
            approvals: Box::new(recorded.clone()),
            proposals: Box::new(recorded.clone()),
        }
    }
}

impl Daemon for Supplied {
    fn spaces(&self) -> &dyn Spaces {
        &*self.spaces
    }

    fn worktrees(&self) -> &dyn Worktrees {
        &*self.worktrees
    }

    fn repositories(&self) -> &dyn Repositories {
        &*self.repositories
    }

    fn local_config(&self) -> &dyn LocalConfig {
        &*self.local_config
    }

    fn settings(&self) -> &dyn Settings {
        &*self.settings
    }

    fn environments(&self) -> &dyn Environments {
        &*self.environments
    }

    fn threads(&self) -> &dyn Threads {
        &*self.threads
    }

    fn queue(&self) -> &dyn Queue {
        &*self.queue
    }

    fn messages(&self) -> &dyn Messages {
        &*self.messages
    }

    fn alerts(&self) -> &dyn Alerts {
        &*self.alerts
    }

    fn forge(&self) -> &dyn Forge {
        &*self.forge
    }

    fn machines(&self) -> &dyn Machines {
        &*self.machines
    }

    fn links(&self) -> &dyn Links {
        &*self.links
    }

    fn permissions(&self) -> &dyn Permissions {
        &*self.permissions
    }

    fn notices(&self) -> &dyn Notices {
        &*self.notices
    }

    fn approvals(&self) -> &dyn Approvals {
        &*self.approvals
    }

    fn proposals(&self) -> &dyn Proposals {
        &*self.proposals
    }
}

/// The records of one workspace of the repository `repo`, numbered 1, and
/// of the threads its reviews open, kept in memory.
pub(crate) struct StandInRecords {
    pub(crate) workspace: &'static str,
    pub(crate) name: &'static str,
    pub(crate) threads: Mutex<Vec<Thread>>,
}

impl StandInRecords {
    /// Resolve the thread `number` with `outcome`, or reopen it without one,
    /// as its holder.
    pub(crate) fn resolve(&self, number: ItemNumber, outcome: Option<Outcome>) {
        let mut threads = self.threads.lock().unwrap();
        let thread = (threads.iter_mut())
            .find(|thread| thread.number == number)
            .unwrap();
        thread.resolution = outcome.map(|outcome| Resolution {
            outcome,
            by: Sender::Space,
            by_space: Some(self.workspace.into()),
            resolved_at: UnixTime::from_seconds(1),
        });
    }

    /// Post `text` in the thread `number` from its holder's side, as its
    /// workspace's agent does.
    pub(crate) fn post_as_holder(&self, number: ItemNumber, text: &str) {
        let mut threads = self.threads.lock().unwrap();
        let thread = (threads.iter_mut())
            .find(|thread| thread.number == number)
            .unwrap();
        let id = thread.id * 100 + i64::try_from(thread.posts.len()).unwrap();
        let mut post = Self::shoal_post(id, text, Vec::new());
        (post.side, post.sender) = (Some(Side::Holder), Sender::Space);
        thread.posts.push(post);
    }

    /// Post `text` in the thread `number` for Shoal, on its opener's side,
    /// as an answer run does.
    pub(crate) fn post_as_shoal(&self, number: ItemNumber, text: &str) {
        let mut threads = self.threads.lock().unwrap();
        let thread = (threads.iter_mut())
            .find(|thread| thread.number == number)
            .unwrap();
        let id = thread.id * 100 + i64::try_from(thread.posts.len()).unwrap();
        thread.posts.push(Self::shoal_post(id, text, Vec::new()));
    }

    /// Open the user's comment `name` of the pending review `review`,
    /// whose posts are held; its number.
    pub(crate) fn comment(&self, review: ReviewId, name: &str) -> ItemNumber {
        let mut threads = self.threads.lock().unwrap();
        let item = u32::try_from(threads.len()).unwrap() + 1;
        let id = i64::from(item);
        let mut post = Self::shoal_post(id, name, Vec::new());
        post.sender = Sender::User;
        let number = ItemNumber {
            space: SpaceNumber::new(1),
            item,
        };
        threads.push(Thread {
            id,
            number,
            space_id: self.workspace.into(),
            space: self.name.into(),
            kind: ThreadKind::Review,
            finding: Some(Finding {
                severity: None,
                review: Some(review),
            }),
            name: name.to_owned(),
            opener: Sender::User,
            opener_space: None,
            holder: Holder::Space(ThreadSpace::here(self.workspace.into())),
            created_at: UnixTime::from_seconds(id),
            posts: vec![post],
            resolution: None,
            working: false,
            held: true,
            changes: Vec::new(),
        });
        number
    }

    /// A post from Shoal saying `text`, pointing at `code`.
    fn shoal_post(id: i64, text: &str, code: Vec<CodeRef>) -> Post {
        Post {
            id,
            created_at: UnixTime::from_seconds(id),
            side: Some(Side::Opener),
            sender: Sender::Shoal,
            space: None,
            post: NewPost {
                text: text.to_owned(),
                ..NewPost::default()
            },
            files: Vec::new(),
            code,
            changes: Vec::new(),
            in_chat: false,
            forwarded_to: None,
            alert: None,
        }
    }
}

impl Records for StandInRecords {
    fn spaces(&self) -> &dyn SpaceRecords {
        self
    }

    fn threads(&self) -> &dyn ThreadRecords {
        self
    }
}

impl SpaceRecords for StandInRecords {
    /// The workspace's name, or the name of the space `parent` above it.
    fn space_name(&self, _db: &Connection, id: &SpaceId) -> Result<Option<SpaceName>> {
        Ok(match id.as_str() {
            id if id == self.workspace => Some(self.name.into()),
            "parent" => Some("coordinator".into()),
            _ => None,
        })
    }

    fn thread_space(&self, db: &Connection, id: &SpaceId) -> Result<ThreadSpace> {
        Ok(ThreadSpace {
            name: self.space_name(db, id)?,
            ..ThreadSpace::here(id.clone())
        })
    }

    fn workspaces(
        &self,
        _db: &Connection,
        repository: Option<&RepositoryId>,
    ) -> Result<Vec<SpaceId>> {
        let listed = repository.is_none_or(|repository| repository.as_str() == "repo");
        Ok(listed.then(|| self.workspace.into()).into_iter().collect())
    }
}

impl ThreadRecords for StandInRecords {
    fn open_finding(&self, tx: &Write<'_>, finding: &FindingThread<'_>) -> Result<i64> {
        let mut threads = self.threads.lock().unwrap();
        let item = u32::try_from(threads.len()).unwrap() + 1;
        let thread = finding_thread(item, self.name, finding);
        // Its row, which what refers to a thread names.
        tx.execute(
            "INSERT INTO threads(id,number) VALUES (?1,?2)",
            rusqlite::params![thread.id, item],
        )?;
        let id = thread.id;
        threads.push(thread);
        Ok(id)
    }

    fn fixed_finding(
        &self,
        _db: &Connection,
        workspace: &SpaceId,
        number: ItemNumber,
    ) -> Result<Option<i64>> {
        let threads = self.threads.lock().unwrap();
        let found = threads.iter().find(|thread| thread.number == number);
        Ok(found
            .filter(|thread| fixed_in(thread, workspace))
            .map(|thread| thread.id))
    }

    fn reopen_finding(
        &self,
        _tx: &Write<'_>,
        workspace: &SpaceId,
        id: i64,
        why: &str,
    ) -> Result<bool> {
        let mut threads = self.threads.lock().unwrap();
        let Some(thread) = threads.iter_mut().find(|thread| thread.id == id) else {
            return Ok(false);
        };
        if !fixed_in(thread, workspace) {
            return Ok(false);
        }
        thread.resolution = None;
        let post = Self::shoal_post(thread.id * 100, why, Vec::new());
        thread.posts.push(post);
        Ok(true)
    }

    fn drop_review_threads(&self, _tx: &Write<'_>, review: ReviewId) -> Result<()> {
        let mut threads = self.threads.lock().unwrap();
        threads.retain(|thread| thread.finding.and_then(|finding| finding.review) != Some(review));
        Ok(())
    }

    fn release_review_threads(&self, _tx: &Write<'_>, review: ReviewId) -> Result<()> {
        let mut threads = self.threads.lock().unwrap();
        let of_review = (threads.iter_mut())
            .filter(|thread| thread.finding.and_then(|finding| finding.review) == Some(review));
        of_review.for_each(|thread| thread.held = false);
        Ok(())
    }

    fn review_threads(&self, _db: &Connection, review: ReviewId) -> Result<Vec<Thread>> {
        let threads = self.threads.lock().unwrap();
        Ok((threads.iter())
            .filter(|thread| thread.finding.and_then(|finding| finding.review) == Some(review))
            .cloned()
            .collect())
    }

    fn threads(&self, _db: &Connection, ids: &[i64]) -> Result<Vec<Thread>> {
        let threads = self.threads.lock().unwrap();
        Ok((ids.iter())
            .filter_map(|id| threads.iter().find(|thread| thread.id == *id).cloned())
            .collect())
    }

    fn awaiting_answers(&self, _db: &Connection) -> Result<Vec<AwaitedPost>> {
        let threads = self.threads.lock().unwrap();
        let waiting = threads
            .iter()
            .filter(|thread| thread.awaits() == Some(Side::Opener));
        Ok((waiting.filter_map(|thread| {
            let post = thread.last_turn()?.id;
            Some(AwaitedPost {
                thread: thread.id,
                post,
            })
        }))
        .collect())
    }
}

/// Whether `thread` is a finding the workspace `workspace` holds resolved
/// `fixed`.
fn fixed_in(thread: &Thread, workspace: &SpaceId) -> bool {
    let fixed =
        (thread.resolution.as_ref()).is_some_and(|resolution| resolution.outcome == Outcome::Fixed);
    fixed && thread.space_id == *workspace
}

/// The thread `1.item` the stand-in's records open for `finding` in the
/// workspace named `name`.
fn finding_thread(item: u32, name: &str, finding: &FindingThread<'_>) -> Thread {
    let id = i64::from(item);
    let space = ThreadSpace {
        id: finding.workspace.clone(),
        name: Some(name.into()),
        number: Some(SpaceNumber::new(1)),
    };
    let code = (finding.code.iter())
        .map(|code| CodeRef {
            id,
            space: space.clone(),
            commit: Some(code.commit.clone()),
            original: code.at.clone(),
            snippet: code.snippet.clone(),
            latest: code.at.clone(),
            state: CodeState::Unchanged,
        })
        .collect();
    Thread {
        id,
        number: ItemNumber {
            space: SpaceNumber::new(1),
            item,
        },
        space_id: finding.workspace.clone(),
        space: name.into(),
        kind: ThreadKind::Review,
        finding: Some(Finding {
            severity: Some(finding.severity),
            review: Some(finding.review),
        }),
        name: finding.title.to_owned(),
        opener: Sender::Shoal,
        opener_space: None,
        holder: Holder::Space(space),
        created_at: UnixTime::from_seconds(id),
        posts: vec![StandInRecords::shoal_post(id, finding.body, code)],
        resolution: None,
        working: false,
        held: true,
        changes: Vec::new(),
    }
}

/// The thread `1.item` of a finding of review 9 of the workspace `work`
/// with `severity` on line 7 of `path`, titled `Problem <item>`, saying
/// `body`.
pub(crate) fn finding(item: u32, path: &str, severity: Severity, body: &str) -> Thread {
    let code = FindingCode {
        commit: "0123456789abcdef".into(),
        at: CodeAt {
            path: path.into(),
            lines: Some(shoal_protocol::code::Lines { start: 6, end: 7 }),
            blob: None,
        },
        snippet: None,
    };
    let title = format!("Problem {item}");
    let finding = FindingThread {
        review: ReviewId(9),
        workspace: &"work".into(),
        severity,
        title: &title,
        body,
        code: std::slice::from_ref(&code),
    };
    finding_thread(item, "fix-login", &finding)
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
                request.number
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
    fn request(&self, _db: &Connection, key: &str) -> Result<Option<ApprovalRequest>> {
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

    fn deciding(&self, _db: &Connection) -> Result<Vec<ApprovalRequest>> {
        Ok(self.pending_at(GateStep::Deciding))
    }

    fn stranded(&self, _db: &Connection) -> Result<Vec<ApprovalRequest>> {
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
