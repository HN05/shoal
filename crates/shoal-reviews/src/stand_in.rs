//! The service over stand-ins for the rest of the daemon, which the tests
//! of reviews build, with one workspace in a worktree of a real repository.
//! Each interface is `Absent` unless the fixture's records stand in for it.
use shoal_ids::repository_ids::RepositoryId;
use shoal_store::{Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use anyhow::Result;
use shoal_daemon_base::{Absent, gates::Gates};
use shoal_ids::space_ids::SpaceId;
use shoal_ids::space_ids::SpaceNumber;
use shoal_protocol::code::{CodeAt, CodeRef, CodeState};
use shoal_protocol::item_numbers::ItemNumber;
use shoal_protocol::reviews::{ReviewId, Severity};
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::threads::{
    Finding, Holder, NewPost, Outcome, Post, Resolution, Sender, Side, Thread, ThreadKind,
    ThreadSpace,
};
use shoal_protocol::time::UnixTime;
use shoal_store::Store;
use shoal_store::test_support::seeds;

use crate::{
    Reviews,
    config::{Config, Effective, repo::ConfigLayers},
    daemon::{
        Alerts, Daemon, FindingCode, FindingThread, Forge, Machines, Messages, Notices, Pulls,
        Records, Repositories, ReviewerSpaces, Scope, Settings, SpaceRecords, Spaces,
        ThreadRecords, Threads, Worktrees,
    },
    model::Workspace,
    shoal_dirs, test_support,
};

mod alerts;
mod messages;
mod notices;
mod reviewer_spaces;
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
    pub(crate) workspace: Workspace,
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
        let workspace = workspace(worktree);
        let store = store(root.path().join("state.sqlite3"), "workspace").await;
        let records = Arc::new(StandInRecords {
            workspace: "workspace",
            name: "fix-login",
            threads: Mutex::default(),
        });
        let gates = Arc::new(Gates::default());
        let signals = Arc::new(shoal_daemon_base::signals::Signals::default());
        let claims = shoal_daemon_base::claims::Claims::new(store.clone(), signals);
        let reviews = Reviews::new(store, gates, Arc::new(claims), records.clone());
        let recorded = Recorded(Arc::new(State {
            config: Mutex::new(test_support::global_config(config)),
            workspace: workspace.clone(),
            messages: Mutex::default(),
            notices: Mutex::default(),
            threads_changed: Default::default(),
            in_chat: Default::default(),
        }));
        Self {
            root,
            records,
            reviews: Arc::new(reviews),
            daemon: Arc::new(Supplied::recorded(&recorded)),
            recorded,
            workspace,
        }
    }

    pub(crate) fn selector(&self) -> SpaceSelector {
        SpaceSelector::id(&self.workspace.id)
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
        "started_at": 0, "worktree_id": "workspace", "workdir": {
            "kind": "worktree",
            "id": "workspace", "branch": "fix-login",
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
    config: Mutex<Config>,
    workspace: Workspace,
    /// The messages queued for the workspace's agents.
    pub(crate) messages: Mutex<Vec<String>>,
    /// What its coordinator was told.
    pub(crate) notices: Mutex<Vec<String>>,
    /// How many times reviews told what waits for threads that theirs
    /// changed.
    pub(crate) threads_changed: std::sync::atomic::AtomicUsize,
    /// Whether the workspace became a chat, which keeps its reviews.
    pub(crate) in_chat: std::sync::atomic::AtomicBool,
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

/// One stand-in per interface reviews take of the rest of the daemon.
pub(crate) struct Supplied {
    spaces: Box<dyn Spaces>,
    worktrees: Box<dyn Worktrees>,
    repositories: Box<dyn Repositories>,
    settings: Box<dyn Settings>,
    threads: Box<dyn Threads>,
    messages: Box<dyn Messages>,
    alerts: Box<dyn Alerts>,
    forge: Box<dyn Forge>,
    machines: Box<dyn Machines>,
    notices: Box<dyn Notices>,
    reviewer_spaces: Box<dyn ReviewerSpaces>,
    pulls: Box<dyn Pulls>,
    scope: Box<dyn Scope>,
}

impl Supplied {
    /// The fixture's records for every interface but the repositories, the
    /// forge, the other machines, the PRs and the scope, which are `Absent`.
    fn recorded(recorded: &Recorded) -> Self {
        Self {
            spaces: Box::new(recorded.clone()),
            worktrees: Box::new(recorded.clone()),
            repositories: Box::new(Absent),
            settings: Box::new(recorded.clone()),
            threads: Box::new(recorded.clone()),
            messages: Box::new(recorded.clone()),
            alerts: Box::new(recorded.clone()),
            forge: Box::new(Absent),
            machines: Box::new(Absent),
            notices: Box::new(recorded.clone()),
            reviewer_spaces: Box::new(recorded.clone()),
            pulls: Box::new(Absent),
            scope: Box::new(Absent),
        }
    }
}

impl Daemon for Supplied {
    fn spaces(&self) -> &dyn Spaces {
        &*self.spaces
    }

    fn reviewer_spaces(&self) -> &dyn ReviewerSpaces {
        &*self.reviewer_spaces
    }

    fn pulls(&self) -> &dyn Pulls {
        &*self.pulls
    }

    fn scope(&self) -> &dyn Scope {
        &*self.scope
    }

    fn worktrees(&self) -> &dyn Worktrees {
        &*self.worktrees
    }

    fn repositories(&self) -> &dyn Repositories {
        &*self.repositories
    }

    fn settings(&self) -> &dyn Settings {
        &*self.settings
    }

    fn threads(&self) -> &dyn Threads {
        &*self.threads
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

    fn notices(&self) -> &dyn Notices {
        &*self.notices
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
                reviewer: false,
            }),
            name: name.to_owned(),
            opener: Sender::User,
            opener_space: None,
            numbers: Vec::new(),
            holder: Holder::Space(ThreadSpace::here(self.workspace.into())),
            created_at: UnixTime::from_seconds(id),
            posts: vec![post],
            resolution: None,
            settling: None,
            working: false,
            held: true,
            edits: Vec::new(),
        });
        number
    }

    /// A post from Shoal saying `text`, pointing at `code`.
    fn shoal_post(id: i64, text: &str, code: Vec<CodeRef>) -> Post {
        Post {
            id,
            number: u32::try_from(id).unwrap(),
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
            edits: Vec::new(),
            in_chat: false,
            forwarded_to: None,
            invited: Vec::new(),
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
    /// The workspace, or the space `parent` above it, by its name.
    fn thread_space(&self, _db: &Read<'_>, id: &SpaceId) -> Result<ThreadSpace> {
        let name = match id.as_str() {
            id if id == self.workspace => Some(self.name.into()),
            "parent" => Some("coordinator".into()),
            _ => None,
        };
        Ok(ThreadSpace {
            name,
            ..ThreadSpace::here(id.clone())
        })
    }

    fn workspaces(
        &self,
        _: &shoal_store::State,
        repository: Option<&RepositoryId>,
    ) -> Vec<SpaceId> {
        let listed = repository.is_none_or(|repository| repository.as_str() == "repo");
        listed.then(|| self.workspace.into()).into_iter().collect()
    }
}

impl ThreadRecords for StandInRecords {
    fn open_finding(&self, tx: &Write<'_>, finding: &FindingThread<'_>) -> Result<i64> {
        let mut threads = self.threads.lock().unwrap();
        let item = u32::try_from(threads.len()).unwrap() + 1;
        let thread = finding_thread(item, self.name, finding);
        // Its number, which what refers to a thread names.
        shoal_store::test_support::seeds::thread_number(tx, thread.id, item);
        let id = thread.id;
        threads.push(thread);
        Ok(id)
    }

    fn fixed_finding(
        &self,
        _read: &Read<'_>,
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
        (workspace, _reviewer): (&SpaceId, &SpaceId),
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

    fn review_threads(&self, _read: &Read<'_>, review: ReviewId) -> Result<Vec<Thread>> {
        let threads = self.threads.lock().unwrap();
        Ok((threads.iter())
            .filter(|thread| thread.finding.and_then(|finding| finding.review) == Some(review))
            .cloned()
            .collect())
    }

    fn threads(&self, _read: &Read<'_>, ids: &[i64]) -> Result<Vec<Thread>> {
        let threads = self.threads.lock().unwrap();
        Ok((ids.iter())
            .filter_map(|id| threads.iter().find(|thread| thread.id == *id).cloned())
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
            reviewer: true,
        }),
        name: finding.title.to_owned(),
        opener: Sender::Space,
        opener_space: Some(ThreadSpace::here(finding.reviewer.clone())),
        numbers: Vec::new(),
        holder: Holder::Space(space),
        created_at: UnixTime::from_seconds(id),
        posts: vec![StandInRecords::shoal_post(id, finding.body, code)],
        resolution: None,
        settling: None,
        working: false,
        held: true,
        edits: Vec::new(),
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
        reviewer: &"reviewer".into(),
        workspace: &"work".into(),
        severity,
        title: &title,
        body,
        code: std::slice::from_ref(&code),
    };
    finding_thread(item, "fix-login", &finding)
}
