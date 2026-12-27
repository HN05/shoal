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
use shoal_protocol::reach::Question;
use shoal_protocol::references::Reference;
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
        Agents, Alerts, Daemon, FindingCode, FindingThread, Forge, ForgeCommentThread,
        ForgeThreads, Machines, Messages, Notices, Pulls, Records, Repositories, ReviewerSpaces,
        Scope, Settings, SpaceRecords, Spaces, ThreadRecords, Threads, Worktrees,
    },
    forge::items::{action::ThreadChange, reference::ItemRef, review::NewReview},
    model::{Space, Workspace},
    shoal_dirs, test_support,
};

mod agents;
mod alerts;
pub(crate) mod forge;
mod messages;
mod notices;
mod repositories;
pub(crate) mod reviewed;
mod reviewer_spaces;
mod scope;
mod settings;
mod spaces;
mod threads;
mod worktrees;

pub(crate) const TESTED: shoal_store::Schemas = &[&crate::SCHEMA, &shoal_daemon_base::SCHEMA];

pub(crate) struct Fixture {
    pub(crate) root: tempfile::TempDir,
    pub(crate) reviews: Arc<Reviews>,
    pub(crate) records: Arc<StandInRecords>,
    pub(crate) daemon: Arc<Supplied>,
    pub(crate) recorded: Recorded,
    pub(crate) workspace: Workspace,
}

impl Drop for Fixture {
    /// The temporary directory cannot delete the read-only checkouts of the
    /// reviews still running on its own.
    fn drop(&mut self) {
        let _ = shoal_dirs::remove_dir_opening(self.root.path());
    }
}

impl Fixture {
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
            stalled: Mutex::default(),
            notices: Mutex::default(),
            threads_changed: Default::default(),
            in_chat: Default::default(),
            chat: Mutex::default(),
            reached: Mutex::default(),
            posted: Mutex::default(),
            post_failures: Mutex::default(),
            on_post: Mutex::default(),
            records: records.clone(),
            forge_threads: Mutex::default(),
            thread_changes: Mutex::default(),
            thread_change_failures: Mutex::default(),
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

    /// A chat of the workspace's repository that links the PR at `url`.
    pub(crate) fn chat_linking(&self, url: &str) -> SpaceSelector {
        let mut chat =
            shoal_protocol::test_support::chat("chat", Some("repo"), "chat", "/repo".as_ref());
        chat.links.prs = vec![crate::model::LinkedItem {
            url: url.parse().unwrap(),
            title: None,
        }];
        let selector = SpaceSelector::id(&chat.id);
        *self.recorded.chat.lock().unwrap() = Some(chat);
        selector
    }
}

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

pub(crate) struct State {
    config: Mutex<Config>,
    workspace: Workspace,
    pub(crate) messages: Mutex<Vec<String>>,
    pub(crate) stalled: Mutex<Option<crate::daemon::Stalled>>,
    pub(crate) notices: Mutex<Vec<String>>,
    pub(crate) threads_changed: std::sync::atomic::AtomicUsize,
    pub(crate) in_chat: std::sync::atomic::AtomicBool,
    /// A chat beside the workspace, which spaces select by its ID.
    pub(crate) chat: Mutex<Option<Space>>,
    /// The questions whose answer is yes for every caller and space.
    pub(crate) reached: Mutex<Vec<Question>>,
    /// The reviews posted on the forge, with their PRs.
    pub(crate) posted: Mutex<Vec<(ItemRef, NewReview)>>,
    /// How the forge fails the next posts, the first first.
    pub(crate) post_failures: Mutex<std::collections::VecDeque<forge::PostFailure>>,
    /// What runs as the forge receives a post, before it records it.
    pub(crate) on_post: Mutex<Option<Box<dyn Fn() + Send>>>,
    /// The records of the workspace and its threads.
    records: Arc<StandInRecords>,
    /// The review threads the forge holds.
    pub(crate) forge_threads: Mutex<ForgeThreads>,
    /// The replies and resolutions sent to the forge's review threads.
    pub(crate) thread_changes: Mutex<Vec<ThreadChange>>,
    /// How many of the next changes to review threads the forge refuses.
    pub(crate) thread_change_failures: Mutex<u32>,
}

impl State {
    fn settings_now(&self) -> Result<Effective> {
        let config = self.config.lock().unwrap();
        config.resolve(&ConfigLayers::default())
    }
}

#[derive(Clone)]
pub(crate) struct Recorded(Arc<State>);

impl std::ops::Deref for Recorded {
    type Target = State;

    fn deref(&self) -> &State {
        &self.0
    }
}

pub(crate) struct Supplied {
    spaces: Box<dyn Spaces>,
    worktrees: Box<dyn Worktrees>,
    repositories: Box<dyn Repositories>,
    settings: Box<dyn Settings>,
    threads: Box<dyn Threads>,
    messages: Box<dyn Messages>,
    agents: Box<dyn Agents>,
    alerts: Box<dyn Alerts>,
    forge: Box<dyn Forge>,
    machines: Box<dyn Machines>,
    notices: Box<dyn Notices>,
    reviewer_spaces: Box<dyn ReviewerSpaces>,
    pulls: Box<dyn Pulls>,
    scope: Box<dyn Scope>,
}

impl Supplied {
    fn recorded(recorded: &Recorded) -> Self {
        Self {
            spaces: Box::new(recorded.clone()),
            worktrees: Box::new(recorded.clone()),
            repositories: Box::new(recorded.clone()),
            settings: Box::new(recorded.clone()),
            threads: Box::new(recorded.clone()),
            messages: Box::new(recorded.clone()),
            agents: Box::new(recorded.clone()),
            alerts: Box::new(recorded.clone()),
            forge: Box::new(recorded.clone()),
            machines: Box::new(Absent),
            notices: Box::new(recorded.clone()),
            reviewer_spaces: Box::new(recorded.clone()),
            pulls: Box::new(Absent),
            scope: Box::new(recorded.clone()),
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

    fn agents(&self) -> &dyn Agents {
        &*self.agents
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

pub(crate) struct StandInRecords {
    pub(crate) workspace: &'static str,
    pub(crate) name: &'static str,
    pub(crate) threads: Mutex<Vec<Thread>>,
}

impl StandInRecords {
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
            holds: Vec::new(),
        });
        number
    }

    fn shoal_post(id: i64, text: &str, code: Vec<CodeRef>) -> Post {
        Post {
            id,
            number: u32::try_from(id).unwrap(),
            created_at: UnixTime::from_seconds(id),
            amended_at: None,
            side: Some(Side::Opener),
            sender: Sender::Shoal,
            space: None,
            post: NewPost {
                text: text.to_owned(),
                ..NewPost::default()
            },
            files: Vec::new(),
            references: code.into_iter().map(Reference::Code).collect(),
            edits: Vec::new(),
            in_chat: false,
            forwarded_to: None,
            invited: Vec::new(),
            reactions: Vec::new(),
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

    fn agent(&self, state: &shoal_store::State, id: &SpaceId) -> Option<crate::agent::Agent> {
        shoal_store::executions::agent_execution(state, id).map(|execution| execution.agent)
    }
}

impl ThreadRecords for StandInRecords {
    fn open_forge_comment(&self, tx: &Write<'_>, comment: &ForgeCommentThread<'_>) -> Result<i64> {
        let finding = FindingThread {
            review: comment.review,
            reviewer: comment.workspace,
            workspace: comment.workspace,
            severity: Severity::Nit,
            title: comment.body,
            body: comment.post,
            code: comment.code,
        };
        let id = self.open_finding(tx, &finding)?;
        let mut threads = self.threads.lock().unwrap();
        if let Some(thread) = threads.iter_mut().find(|thread| thread.id == id) {
            thread.finding = Some(Finding {
                severity: None,
                review: Some(comment.review),
                reviewer: false,
            });
            (thread.opener, thread.opener_space, thread.held) = (Sender::User, None, false);
        }
        Ok(id)
    }

    fn open_finding(&self, tx: &Write<'_>, finding: &FindingThread<'_>) -> Result<i64> {
        let mut threads = self.threads.lock().unwrap();
        let item = u32::try_from(threads.len()).unwrap() + 1;
        let thread = finding_thread(item, self.name, finding);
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

fn fixed_in(thread: &Thread, workspace: &SpaceId) -> bool {
    let fixed =
        (thread.resolution.as_ref()).is_some_and(|resolution| resolution.outcome == Outcome::Fixed);
    fixed && thread.space_id == *workspace
}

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
        holds: Vec::new(),
    }
}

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
