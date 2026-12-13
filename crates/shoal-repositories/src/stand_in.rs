//! The service over stand-ins for the rest of the daemon, which the
//! repositories' tests build. Each interface is `Absent` unless the
//! fixture's records stand in for it or a test supplies it.
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, atomic::AtomicBool},
};

use shoal_daemon_base::{
    Absent, config_state::ConfigState, file_access::FileAccess, forge_access::ForgeAccess,
    gates::Gates, notifications::Coordinators, notifications::Notifications,
};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{
    model::{Base, Checkout, Repository, Space, Workspace},
    paths::Paths,
};
use shoal_store::Store;
use shoal_store::test_support::seeds;

use crate::{
    Repositories,
    daemon::{
        Agents, AlertRecords, ApprovalRecords, Branches, Containers, Daemon, Followers, Gate, Host,
        ImportedSessions, Imports, JobRecords, JobWorkspaces, LeaseRecords, Links, OutsideChats,
        Queue, QueueRecords, Records, Removals, Runner, SpaceFiles, SpaceRecords, Spaces,
        TriggerRecords, Worktrees,
    },
};

mod agents;
mod alert_records;
mod approval_records;
pub(crate) mod containers;
mod followers;
mod gate;
mod host;
mod imported_sessions;
mod imports;
mod job_records;
mod job_workspaces;
mod lease_records;
mod links;
mod outside_chats;
mod queue;
mod queue_records;
mod removals;
mod runner;
mod space_files;
mod space_records;
mod spaces;
mod trigger_records;
mod worktrees;

pub(crate) use queue::SeedBuilds;

/// The service over the stand-ins a test supplies.
pub(crate) struct Fixture {
    pub(crate) root: tempfile::TempDir,
    pub(crate) repositories: Arc<Repositories>,
    pub(crate) daemon: Arc<Supplied>,
    pub(crate) recorded: Recorded,
    pub(crate) file_access: Arc<FileAccess>,
    store: Store,
    config: Arc<ConfigState>,
}

impl Fixture {
    pub(crate) async fn new() -> Self {
        Self::supplying(|_| {}).await
    }

    /// The service over the stand-ins `supply` puts in place of the
    /// fixture's own.
    pub(crate) async fn supplying(supply: impl FnOnce(&mut Supplied)) -> Self {
        Self::in_root(tempfile::tempdir().unwrap(), supply).await
    }

    /// [`Self::supplying`] in a home whose name Spotlight indexes, unlike
    /// `tempfile`'s `.tmp` directories, so the excluded root layout has
    /// something to change.
    pub(crate) async fn indexed(supply: impl FnOnce(&mut Supplied)) -> Self {
        let root = tempfile::Builder::new()
            .prefix("indexed")
            .tempdir_in("/tmp");
        Self::in_root(root.unwrap(), supply).await
    }

    /// The service in a home under `root`, over the stand-ins `supply` puts
    /// in place of the fixture's own.
    async fn in_root(root: tempfile::TempDir, supply: impl FnOnce(&mut Supplied)) -> Self {
        let paths = Paths::for_test(std::fs::canonicalize(root.path()).unwrap());
        std::fs::create_dir_all(&paths.state).unwrap();
        let store = shoal_store::test_support::unsynced_store_with(
            paths.state.join("state.sqlite3"),
            crate::migrations::TESTED,
        )
        .await
        .unwrap();
        let config = shoal_core::test_support::global_config("");
        let gates = Arc::new(Gates::default());
        let config = Arc::new(ConfigState::new(config, Default::default()));
        let forges = ForgeAccess::without_proxies(store.clone(), gates.clone(), config.clone());
        let recorded = Recorded::default();
        let mut daemon = Supplied::recorded(&recorded);
        supply(&mut daemon);
        let daemon = Arc::new(daemon);
        let file_access = Arc::new(FileAccess::default());
        let signals = Arc::new(shoal_daemon_base::signals::Signals::default());
        let claims = shoal_daemon_base::claims::Claims::new(store.clone(), signals);
        let repositories = Repositories::new(
            store.clone(),
            gates,
            Default::default(),
            Arc::new(claims),
            config.clone(),
            Arc::new(Notifications::new(store.clone())),
            file_access.clone(),
            Arc::new(forges),
            paths,
            Default::default(),
            daemon.clone(),
        );
        Self {
            root,
            repositories: Arc::new(repositories),
            daemon,
            recorded,
            file_access,
            store,
            config,
        }
    }

    /// The configured `root_dir`.
    pub(crate) fn root_dir(&self) -> std::path::PathBuf {
        let repositories = &self.repositories;
        repositories.config().root_dir(&repositories.paths).unwrap()
    }

    /// Make `text` the global config.
    pub(crate) fn configure(&self, text: &str) {
        (self.config).publish(shoal_core::test_support::global_config(text));
    }

    /// Register the checkout or clone URL `source`.
    pub(crate) async fn register(&self, source: impl std::fmt::Display) -> Repository {
        let source = source.to_string().into();
        self.repositories
            .register(source, None, None)
            .await
            .unwrap()
    }

    /// Write the local config of the repository `id`.
    pub(crate) async fn write_local_config(&self, id: &RepositoryId, text: &str) {
        let path = self.repositories.local_config_path(id).await.unwrap();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    /// Record a ready workspace `name` of `repo` in a new worktree on the
    /// branch `name` at `path`, or in its workspaces directory.
    pub(crate) async fn record_workspace(
        &self,
        repo: &Repository,
        name: &str,
        path: Option<PathBuf>,
    ) -> Workspace {
        let path = path.unwrap_or_else(|| repo.workspaces_dir.join(name));
        let worktree = Worktree::add(repo, name, &path);
        let workspace = self.insert_workspace(repo, name, worktree).await;
        let space = Space::from(workspace.clone());
        self.recorded.spaces.lock().unwrap().push(space);
        workspace
    }

    /// Record the ready workspace `name` of `repo` in `worktree`.
    async fn insert_workspace(
        &self,
        repo: &Repository,
        name: &str,
        worktree: Worktree,
    ) -> Workspace {
        let id = SpaceId::generate();
        let path = Path::new(&worktree.path);
        let mut workspace =
            shoal_protocol::test_support::workspace(id.as_str(), repo.id.as_str(), name, path);
        workspace.checkout = Checkout::Created {
            base: Base {
                commit: worktree.base.into(),
                reference: None,
            },
            git_dir: worktree.git_dir.into(),
        };
        let recorded = workspace.clone();
        workspace.number = (self.store)
            .write(move |tx| seeds::workspace(tx, &recorded))
            .await
            .unwrap();
        workspace
    }

    /// Record a chat running in the worktree of `workspace`.
    pub(crate) fn record_chat_in(&self, workspace: &Workspace) -> Space {
        let chat: Space = serde_json::from_value(serde_json::json!({
            "id": SpaceId::generate(),
            "space_state": {"presence": {"state": "ready"}, "agent": {"state": "none"}, "work": {"blocked": false}, "retention": []},
            "workdir": {
                "kind": "worktree",
                "id": workspace.repository.worktree.id, "branch": workspace.branch(),
                "path": workspace.path,
            },
            "number": 2,
            "name": "chat",
            "repository_id": workspace.repository_id(),
            "mode": "chat",
            "started_at": 0,
        }))
        .unwrap();
        self.recorded.spaces.lock().unwrap().push(chat.clone());
        chat
    }
}

/// A worktree Git added for a recorded workspace.
struct Worktree {
    path: String,
    git_dir: String,
    base: String,
}

impl Worktree {
    /// Add a worktree of `repo` at `path` on the new branch `branch`.
    fn add(repo: &Repository, branch: &str, path: &Path) -> Self {
        use shoal_core::test_support::git;
        let path = path.to_str().unwrap().to_owned();
        git(&repo.path, &["worktree", "add", "-q", "-b", branch, &path]);
        let read = |revision| {
            git(Path::new(&path), &["rev-parse", revision])
                .trim()
                .to_owned()
        };
        let (git_dir, base) = (read("--absolute-git-dir"), read("HEAD"));
        Self {
            path,
            git_dir,
            base,
        }
    }
}

/// What the fixture records of the rest of the daemon, which its own
/// stand-ins read: the spaces a test records, whether a test strains the
/// host, and the seed builds the agent queue admitted.
#[derive(Clone, Default)]
pub(crate) struct Recorded {
    spaces: Arc<Mutex<Vec<Space>>>,
    strained: Arc<AtomicBool>,
    /// The workspaces whose CI job runs in their containers.
    container_jobs: Arc<Mutex<Vec<SpaceId>>>,
    pub(crate) seed_builds: SeedBuilds,
}

/// One stand-in per interface the repositories take of the rest of the
/// daemon and of its records.
pub(crate) struct Supplied {
    pub(crate) spaces: Box<dyn Spaces>,
    pub(crate) removals: Box<dyn Removals>,
    pub(crate) worktrees: Box<dyn Worktrees>,
    pub(crate) outside_chats: Box<dyn OutsideChats>,
    pub(crate) imports: Box<dyn Imports>,
    pub(crate) followers: Box<dyn Followers>,
    pub(crate) gate: Box<dyn Gate>,
    pub(crate) runner: Box<dyn Runner>,
    pub(crate) job_workspaces: Box<dyn JobWorkspaces>,
    pub(crate) links: Box<dyn Links>,
    pub(crate) imported_sessions: Box<dyn ImportedSessions>,
    pub(crate) space_files: Box<dyn SpaceFiles>,
    pub(crate) agents: Box<dyn Agents>,
    pub(crate) branches: Box<dyn Branches>,
    pub(crate) host: Box<dyn Host>,
    pub(crate) containers: Box<dyn Containers>,
    pub(crate) queue: Box<dyn Queue>,
    pub(crate) coordinators: Box<dyn Coordinators>,
    pub(crate) space_records: Box<dyn SpaceRecords>,
    pub(crate) lease_records: Box<dyn LeaseRecords>,
    pub(crate) queue_records: Box<dyn QueueRecords>,
    pub(crate) approval_records: Box<dyn ApprovalRecords>,
    pub(crate) job_records: Box<dyn JobRecords>,
    pub(crate) trigger_records: Box<dyn TriggerRecords>,
    pub(crate) alert_records: Box<dyn AlertRecords>,
}

impl Supplied {
    /// The fixture's records for the spaces, the host, the job workspaces
    /// and the agent queue, the store's workspaces, no container runtime,
    /// and `Absent` for the rest.
    fn recorded(recorded: &Recorded) -> Self {
        Self {
            spaces: Box::new(recorded.clone()),
            removals: Box::new(Absent),
            worktrees: Box::new(Absent),
            outside_chats: Box::new(Absent),
            imports: Box::new(Absent),
            followers: Box::new(Absent),
            gate: Box::new(Absent),
            runner: Box::new(Absent),
            job_workspaces: Box::new(recorded.clone()),
            links: Box::new(Absent),
            imported_sessions: Box::new(Absent),
            space_files: Box::new(Absent),
            agents: Box::new(Absent),
            branches: Box::new(Absent),
            host: Box::new(recorded.clone()),
            containers: Box::new(containers::NoRuntime),
            queue: Box::new(recorded.clone()),
            coordinators: Box::new(Absent),
            space_records: Box::new(space_records::Stored),
            lease_records: Box::new(Absent),
            queue_records: Box::new(Absent),
            approval_records: Box::new(Absent),
            job_records: Box::new(Absent),
            trigger_records: Box::new(Absent),
            alert_records: Box::new(Absent),
        }
    }
}

/// The stand-ins of a repository nothing else uses, which a test that
/// removes or moves one supplies: no review, gate run or import works in it;
/// no runner, agent's trust, lease, queued work, request, rerun, kept file
/// or chat holds it; its workspaces own their worktrees; and no conversion
/// hands a space over meanwhile.
pub(crate) fn unused(daemon: &mut Supplied) {
    daemon.removals = Box::new(removals::NoHandovers);
    daemon.worktrees = Box::new(worktrees::Owned);
    daemon.outside_chats = Box::new(outside_chats::NoChats);
    daemon.imports = Box::new(imports::NoImports);
    daemon.gate = Box::new(gate::Idle);
    daemon.runner = Box::new(runner::NoRunners);
    daemon.links = Box::new(links::NoProposals);
    daemon.imported_sessions = Box::new(imported_sessions::NoSessions);
    daemon.space_files = Box::new(space_files::NoFiles);
    daemon.agents = Box::new(agents::Untrusted);
    daemon.space_records = Box::new(space_records::Unused);
    daemon.lease_records = Box::new(lease_records::NoLeases);
    daemon.queue_records = Box::new(queue_records::Empty);
    daemon.approval_records = Box::new(approval_records::NoRequests);
    daemon.job_records = Box::new(job_records::NoReruns);
    daemon.trigger_records = Box::new(trigger_records::NoTriggers);
    daemon.alert_records = Box::new(alert_records::NoAttachments);
}

/// Supply no follower of a repository's local config.
pub(crate) fn unfollowed(daemon: &mut Supplied) {
    daemon.followers = Box::new(followers::NoFollowers);
}

impl Daemon for Supplied {
    fn spaces(&self) -> &dyn Spaces {
        &*self.spaces
    }

    fn removals(&self) -> &dyn Removals {
        &*self.removals
    }

    fn worktrees(&self) -> &dyn Worktrees {
        &*self.worktrees
    }

    fn outside_chats(&self) -> &dyn OutsideChats {
        &*self.outside_chats
    }

    fn imports(&self) -> &dyn Imports {
        &*self.imports
    }

    fn followers(&self) -> &dyn Followers {
        &*self.followers
    }

    fn gate(&self) -> &dyn Gate {
        &*self.gate
    }

    fn runner(&self) -> &dyn Runner {
        &*self.runner
    }

    fn job_workspaces(&self) -> &dyn JobWorkspaces {
        &*self.job_workspaces
    }

    fn links(&self) -> &dyn Links {
        &*self.links
    }

    fn imported_sessions(&self) -> &dyn ImportedSessions {
        &*self.imported_sessions
    }

    fn space_files(&self) -> &dyn SpaceFiles {
        &*self.space_files
    }

    fn agents(&self) -> &dyn Agents {
        &*self.agents
    }

    fn branches(&self) -> &dyn Branches {
        &*self.branches
    }

    fn host(&self) -> &dyn Host {
        &*self.host
    }

    fn containers(&self) -> &dyn Containers {
        &*self.containers
    }

    fn queue(&self) -> &dyn Queue {
        &*self.queue
    }

    fn coordinators(&self) -> &dyn Coordinators {
        &*self.coordinators
    }
}

impl Records for Supplied {
    fn spaces(&self) -> &dyn SpaceRecords {
        &*self.space_records
    }

    fn leases(&self) -> &dyn LeaseRecords {
        &*self.lease_records
    }

    fn queue(&self) -> &dyn QueueRecords {
        &*self.queue_records
    }

    fn approvals(&self) -> &dyn ApprovalRecords {
        &*self.approval_records
    }

    fn jobs(&self) -> &dyn JobRecords {
        &*self.job_records
    }

    fn triggers(&self) -> &dyn TriggerRecords {
        &*self.trigger_records
    }

    fn alerts(&self) -> &dyn AlertRecords {
        &*self.alert_records
    }
}
