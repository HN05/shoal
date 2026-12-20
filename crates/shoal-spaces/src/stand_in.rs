//! The service over stand-ins for the rest of the daemon, which the spaces'
//! tests build. Each interface is `Absent` unless the fixture's records
//! stand in for it or a test supplies it.
use shoal_daemon_base::forge_access::ForgeAccess;
use shoal_protocol::references::WrittenIn;
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use anyhow::{Result, ensure};
use futures_util::future::BoxFuture;
use shoal_coordination::Coordination;
use shoal_daemon_base::alerts::AlertKind;
use shoal_daemon_base::config_state::ConfigState;
use shoal_daemon_base::file_access::FileAccess;
use shoal_daemon_base::gates::Gates;
use shoal_daemon_base::notifications::Notifications;
use shoal_daemon_base::signals::Signals;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::agent::Agent;
use shoal_protocol::model::{Repository, Space, Workspace};
use shoal_protocol::paths::Paths;
use shoal_protocol::space_names::{SpaceName, SpaceSelector};
use shoal_protocol::threads::Thread;

use crate::Spaces;
use crate::alerts::NewAlert;
use crate::daemon::*;
use crate::removing::Removing;
use crate::repository::Selector;
use crate::scope::Caller;
use crate::store::Store;

pub(crate) use shoal_core::test_support::*;

/// Keeps Git from creating a linked worktree of a repository until it
/// drops: it makes the directory of the worktrees' admin directories
/// read-only, so a creation fails after its record exists.
pub(crate) struct BlockedWorktrees(PathBuf);

pub(crate) fn block_worktrees(checkout: &Path) -> BlockedWorktrees {
    use std::os::unix::fs::PermissionsExt;
    let directory = checkout.join(".git/worktrees");
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(0o555)).unwrap();
    BlockedWorktrees(directory)
}

impl Drop for BlockedWorktrees {
    fn drop(&mut self) {
        use std::os::unix::fs::PermissionsExt;
        let writable = std::fs::Permissions::from_mode(0o755);
        std::fs::set_permissions(&self.0, writable).unwrap();
    }
}

pub(crate) mod agents;
pub(crate) mod alert_records;
pub(crate) mod assignees;
pub(crate) mod callers;
pub(crate) mod claims;
pub(crate) mod config_rejections;
pub(crate) mod coordination;
pub(crate) mod demos;
pub(crate) mod execution_records;
pub(crate) mod executions;
pub(crate) mod hub;
pub(crate) mod items;
pub(crate) mod job_records;
pub(crate) mod lease_records;
pub(crate) mod leases;
pub(crate) mod link_records;
pub(crate) mod links;
pub(crate) mod machines;
pub(crate) mod merges;
pub(crate) mod messages;
pub(crate) mod number_records;
pub(crate) mod places;
pub(crate) mod pool_records;
pub(crate) mod pull_requests;
pub(crate) mod queue;
pub(crate) mod queue_records;
mod recorded;
pub(crate) mod relay;
pub(crate) mod repositories;
pub(crate) mod repository_records;
pub(crate) mod review_records;
pub(crate) mod reviews;
pub(crate) mod runner;
pub(crate) mod saved_records;
pub(crate) mod seeds;
mod service;
pub(crate) mod settings;
pub(crate) mod stops;
mod supplied;
pub(crate) mod syncs;
pub(crate) mod turn_records;
pub(crate) mod usage;
pub(crate) mod wake_records;
pub(crate) mod watches;
mod worker_records;

pub(crate) use recorded::Recorded;
use recorded::{RunningAgents, State};
pub(crate) use supplied::Supplied;

/// The global config a fixture starts with unless its test gives another.
pub(crate) const CONFIG: &str = "[cleanup]\ngrace_minutes = 0\n";

/// What a test puts in place of `Absent` for the interfaces it reaches.
pub(crate) type Supply = Arc<dyn Fn(&mut Supplied) + Send + Sync>;

pub(crate) struct Fixture {
    pub(crate) root: tempfile::TempDir,
    pub(crate) daemon: Arc<StandIn>,
}

impl Fixture {
    /// The service on a machine alone, as [`Supplied::alone`] says.
    pub(crate) async fn new() -> Self {
        Self::with_config(CONFIG).await
    }

    /// The service on a machine alone, as [`Supplied::alone`] says, under
    /// the global config `text`.
    pub(crate) async fn with_config(text: &str) -> Self {
        Self::supplying(text, Supplied::alone).await
    }

    /// The service under the global config `text`, over the fixture's
    /// records and the stand-ins `supply` puts in place of `Absent`.
    pub(crate) async fn supplying(
        text: &str,
        supply: impl Fn(&mut Supplied) + Send + Sync + 'static,
    ) -> Self {
        let root = tempfile::tempdir_in("/tmp").unwrap();
        let paths = Paths::for_test(root.path());
        std::fs::create_dir_all(&paths.state).unwrap();
        shoal_core::test_support::write_global_config(&paths, text);
        let config = Arc::new(ConfigState::new(
            shoal_core::test_support::global_config(text),
            Default::default(),
        ));
        let daemon = Arc::new(StandIn::open(paths, config, Arc::new(supply)).await);
        Self { root, daemon }
    }

    /// The service a restarted daemon builds over the same state, knowing
    /// only what it recorded there.
    pub(crate) async fn reopen(self) -> Self {
        let (paths, config) = (self.daemon.paths.clone(), self.daemon.config.clone());
        let supply = self.daemon.supply.clone();
        self.daemon.store.shutdown().await;
        drop(self.daemon);
        let daemon = Arc::new(StandIn::open(paths, config, supply).await);
        Self {
            root: self.root,
            daemon,
        }
    }

    /// Another daemon over the same state, as one that starts while this
    /// one still runs would read it.
    pub(crate) async fn open_again(&self) -> Arc<StandIn> {
        let (paths, config) = (self.daemon.paths.clone(), self.daemon.config.clone());
        Arc::new(StandIn::open(paths, config, self.daemon.supply.clone()).await)
    }

    pub(crate) fn daemon(&self) -> Arc<dyn Daemon> {
        self.daemon.clone()
    }

    /// Checked out on `main` with one commit.
    pub(crate) async fn repository(&self, name: &str) -> Repository {
        let checkout = repository(self.root.path(), name);
        (self.register_repository(checkout.to_str().unwrap().into(), None, None))
            .await
            .unwrap()
    }
}

impl Deref for Fixture {
    type Target = StandIn;

    fn deref(&self) -> &StandIn {
        &self.daemon
    }
}

/// As editing the global config and reloading does.
pub(crate) async fn configure(fixture: &Fixture, text: &str) {
    shoal_core::test_support::write_global_config(&fixture.paths, text);
    let config = shoal_core::test_support::global_config(text);
    fixture.config.publish(config);
}

/// The service and coordination's over the fixture's records, with the
/// rest of the daemon as the test supplies it.
pub(crate) struct StandIn {
    pub(crate) spaces: Arc<Spaces>,
    pub(crate) coordination: Coordination,
    pub(crate) store: Store,
    pub(crate) paths: Paths,
    pub(crate) config: Arc<ConfigState>,
    pub(crate) gates: Arc<Gates>,
    /// In the order the removals closed them.
    pub(crate) closed_places: Arc<std::sync::Mutex<Vec<SpaceId>>>,
    /// The sessions renames relabelled, by space, with each new name.
    pub(crate) relabelled_sessions: Arc<std::sync::Mutex<Vec<(SpaceId, SpaceName)>>>,
    agents: Arc<RunningAgents>,
    supplied: Arc<Supplied>,
    supply: Supply,
}

impl StandIn {
    async fn open(paths: Paths, config: Arc<ConfigState>, supply: Supply) -> Self {
        let store = Store::open(paths.state.join("state.db"), crate::migrations::TESTED)
            .await
            .unwrap();
        let gates = Arc::new(Gates::default());
        let notifications = Arc::new(Notifications::new(store.clone()));
        let signals = Arc::new(Signals::default());
        let claims = shoal_daemon_base::claims::Claims::new(store.clone(), signals.clone());
        let claims = Arc::new(claims);
        let removing = Removing::default();
        let agents = Arc::new(RunningAgents::default());
        let closed_places = Arc::default();
        let relabelled_sessions = Arc::default();
        let recorded = Recorded(Arc::new(State {
            store: store.clone(),
            paths: paths.clone(),
            config: config.clone(),
            gates: gates.clone(),
            claims: claims.clone(),
            agents: agents.clone(),
            connections: Default::default(),
            closed_places: Arc::clone(&closed_places),
            relabelled_sessions: Arc::clone(&relabelled_sessions),
            sessions: Default::default(),
            saved: Default::default(),
            removing: removing.clone(),
            spaces: OnceLock::new(),
        }));
        let mut supplied = Supplied::recorded(&recorded);
        supply(&mut supplied);
        let supplied = Arc::new(supplied);
        let operations = shoal_daemon_base::operations::Operations::new(
            paths.clone(),
            gates.clone(),
            store.clone(),
            shoal_daemon_base::operations::Records {
                moves: Arc::new(worker_records::WorkerRecords),
                preparations: Arc::new(worker_records::WorkerRecords),
                merges: Arc::new(worker_records::WorkerRecords),
                unmerges: Arc::new(worker_records::WorkerRecords),
                ..Default::default()
            },
        );
        let operations = Arc::new(operations);
        operations.fake_workers();
        let coordination = Coordination::new(
            store.clone(),
            gates.clone(),
            claims.clone(),
            config.clone(),
            notifications.clone(),
            signals.clone(),
            operations.clone(),
            supplied.clone(),
        );
        let spaces = Arc::new(Spaces::new(
            store.clone(),
            gates.clone(),
            Default::default(),
            claims,
            config.clone(),
            notifications,
            signals,
            paths.clone(),
            Arc::new(FileAccess::default()),
            Arc::new(ForgeAccess::without_proxies(
                store.clone(),
                gates.clone(),
                config.clone(),
            )),
            operations,
            Default::default(),
            removing,
            supplied.clone(),
        ));
        let _ = recorded.spaces.set(Arc::downgrade(&spaces));
        Self {
            spaces,
            coordination,
            store,
            paths,
            config,
            gates,
            closed_places,
            relabelled_sessions,
            agents,
            supplied,
            supply,
        }
    }

    pub(crate) async fn find_repository(
        &self,
        selector: impl Into<Selector>,
    ) -> Result<Repository> {
        self.supplied.recorded.find_repository(selector).await
    }
}

impl shoal_daemon_base::notifications::Coordinators for StandIn {
    fn tell<'a>(
        &'a self,
        alert: NewAlert,
        for_user: bool,
        source: shoal_daemon_base::notifications::Source,
    ) -> BoxFuture<'a, Result<shoal_daemon_base::alerts::Sent>> {
        Box::pin(
            self.coordination
                .send_up_alert(self, alert, for_user, source),
        )
    }
}

impl StandIn {
    /// Selects by ID, so it reads a removed space's log too.
    pub(crate) async fn space_log(
        &self,
        selector: &SpaceSelector,
        filter: shoal_protocol::log::LogFilter,
        limit: u32,
    ) -> Result<Vec<shoal_protocol::log::LogEntry>> {
        let id = match selector {
            SpaceSelector::Id(id) => id.clone(),
            other => self.spaces.space(other).await?.id,
        };
        let shown = crate::events::space_log::read(&self.store, id, filter, limit).await?;
        Ok(shown.entries)
    }

    /// Opens a new question to the space's coordinator, or else the user.
    pub(crate) async fn ask(&self, id: &SpaceId, text: &str) -> Thread {
        use shoal_protocol::threads::{NewPost, ThreadKind, ThreadNumber, ThreadOpening};
        let caller = Caller::of_space(id.clone());
        let opening = ThreadOpening::named(text);
        let thread = (self.coordination).open_thread(
            self,
            &caller,
            opening,
            Some(ThreadKind::Question),
            None,
            &WrittenIn::HERE,
        );
        let thread = thread.await.unwrap();
        let post = NewPost {
            text: text.into(),
            ..NewPost::default()
        };
        let number = ThreadNumber::Full(thread.number);
        (self.coordination.post_to_thread(
            self,
            &caller,
            number,
            post,
            Vec::new(),
            Vec::new(),
            Vec::new(),
            &WrittenIn::HERE,
        ))
        .await
        .unwrap()
    }

    /// The user replies as the thread's holder.
    pub(crate) async fn answer(
        &self,
        number: shoal_protocol::item_numbers::ItemNumber,
        text: &str,
    ) -> Thread {
        use shoal_protocol::threads::{NewPost, ThreadNumber};
        let post = NewPost {
            text: text.into(),
            ..NewPost::default()
        };
        (self.coordination.post_to_thread(
            self,
            Caller::root(),
            ThreadNumber::Full(number),
            post,
            Vec::new(),
            Vec::new(),
            Vec::new(),
            &WrittenIn::HERE,
        ))
        .await
        .unwrap()
    }

    /// One pass of the daemon's cleanup sweep: the spaces' own steps, in the
    /// order the daemon's `cleanup::sweep` runs them. A change there repeats
    /// here.
    pub(crate) async fn sweep(
        &self,
        timers: &mut crate::cleanup::Timers,
    ) -> Result<(), shoal_daemon_base::failures::SweepFailures> {
        use crate::cleanup::{kept_branches, merged, observe_branches, sweep_idle};
        let spaces = &self.spaces;
        let mut failed = shoal_daemon_base::failures::SweepFailures::default();
        let mut step = |name: &str, result: Result<()>| failed.step(name, result);
        step(
            "ownership recheck",
            spaces.recheck_startup_failures(self).await,
        );
        spaces.begin_grace_pass();
        step("branch observation", observe_branches(self).await);
        step("completion cleanup", spaces.sweep_completed(self).await);
        step(
            "started removals",
            spaces.retry_started_removals(self).await,
        );
        let users = shoal_core::process::DirectoryUsers::default();
        step("idle cleanup", sweep_idle(self, timers, &users).await);
        step(
            "merged cleanup",
            merged::sweep(self, &mut timers.merged, &users).await,
        );
        step(
            "kept branches",
            kept_branches::sweep(self, &mut timers.kept_branches).await,
        );
        step("checkpoint expiry", spaces.expire_checkpoints(self).await);
        step("ACP session files", spaces.expire_acp_sessions().await);
        step("result expiry", spaces.expire_results(self).await);
        step("fetched copies", spaces.expire_fetched(self).await);
        step(
            "carried commits",
            spaces.release_unclaimed_carried(self).await,
        );
        step("temporary directories", spaces.sweep_tmp_dirs(self).await);
        step("leftovers", spaces.find_leftovers(self).await);
        step("grace periods", spaces.end_unclaimed_grace().await);
        failed.into_result()
    }

    /// Oldest first.
    pub(crate) async fn done_notices(&self) -> Vec<String> {
        let notifications = self.spaces.notifications.list(false, 100).await.unwrap();
        (notifications.into_iter())
            .filter(|notification| notification.kind == AlertKind::SpaceDone)
            .map(|notification| notification.message)
            .collect()
    }

    /// As `shoal repo add` does.
    pub(crate) async fn register_repository(
        &self,
        source: Selector,
        name: Option<String>,
        clone_path: Option<PathBuf>,
    ) -> Result<Repository> {
        (self.supplied.repositories)
            .register_repository(source, name, clone_path)
            .await
    }

    /// Deletes it when `text` is `None`.
    pub(crate) async fn write_local_config(
        &self,
        id: &RepositoryId,
        toml: Option<String>,
    ) -> Result<PathBuf> {
        let repository = self.find_repository(Selector::from(id)).await?;
        let path = crate::config::repo::local_config_path(&repository.workspaces_dir);
        match toml {
            Some(text) => {
                crate::config::repo::parse(&text)?;
                std::fs::create_dir_all(path.parent().unwrap())?;
                std::fs::write(&path, text)?;
            }
            None => match std::fs::remove_file(&path) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                    return Err(error.into());
                }
                _ => {}
            },
        }
        Ok(path)
    }

    /// Oldest first.
    pub(crate) async fn space_events(
        &self,
        after: Option<crate::events::EventCursor>,
        limit: u32,
    ) -> Result<Vec<crate::events::EventItem>> {
        let (items, _) = crate::events::page(&self.store, after, None, limit).await?;
        Ok(items)
    }

    pub(crate) async fn create_workspace(
        &self,
        repository: impl Into<Selector>,
        name: String,
        base: Option<String>,
        git_profile: Option<&str>,
        path: Option<PathBuf>,
    ) -> Result<Workspace> {
        let new = crate::workspace::NewWorkspace {
            git_profile,
            path,
            ..Default::default()
        };
        (self.spaces)
            .create_workspace_with(self, repository, name, base, new)
            .await
    }

    /// Records the chat as a start does before its agent runs.
    pub(crate) async fn chat(
        &self,
        name: &str,
        mode: impl Into<crate::config::modes::ModeName>,
        repository: Option<&Repository>,
        parent: Option<&SpaceId>,
    ) -> Space {
        self.new_chat(name, mode.into(), (repository, parent), false)
            .await
    }

    /// [`Self::chat`] whose agent `--permission` gives `given`.
    pub(crate) async fn given_chat(
        &self,
        name: &str,
        repository: Option<&Repository>,
        given: crate::config::permissions::PermissionsConfig,
    ) -> Space {
        let new = crate::chats::NewSpaceRecord {
            narrowing: given,
            ..new_chat(name, crate::model::chat_mode(), None, false)
        };
        let repository = repository.map(|repository| repository.id.clone().into());
        (self
            .spaces
            .record_space_without_worktree(self, repository, new))
        .await
        .unwrap()
    }

    /// Records the chat as a `--disposable` start does before its agent
    /// runs.
    pub(crate) async fn disposable_chat(
        &self,
        name: &str,
        repository: Option<&Repository>,
        parent: Option<&SpaceId>,
    ) -> Space {
        let mode = crate::model::chat_mode();
        self.new_chat(name, mode, (repository, parent), true).await
    }

    async fn new_chat(
        &self,
        name: &str,
        mode: crate::config::modes::ModeName,
        (repository, parent): (Option<&Repository>, Option<&SpaceId>),
        disposable: bool,
    ) -> Space {
        let new = new_chat(name, mode, parent, disposable);
        let repository = repository.map(|repository| repository.id.clone().into());
        (self
            .spaces
            .record_space_without_worktree(self, repository, new))
        .await
        .unwrap()
    }

    pub(crate) async fn run_agent(&self, id: &SpaceId) -> ExecutionId {
        self.run_named_agent(id, "claude").await
    }

    /// Records the agent as the execution the agents would record it as.
    /// The stand-in reports it as the space's agent until
    /// [`Self::end_agent`].
    pub(crate) async fn run_named_agent(&self, id: &SpaceId, agent: &str) -> ExecutionId {
        let execution = ExecutionId::generate();
        let mut run = shoal_protocol::test_support::execution(execution.as_str(), id.as_str());
        run.agent = Some(Agent::from(agent));
        run.mode = Some("worker".parse().unwrap());
        (self
            .store
            .write(move |tx| shoal_store::test_support::seeds::execution(tx, &run)))
        .await
        .unwrap();
        self.agents.start(&execution, id, agent.into());
        execution
    }

    /// Deletes the execution's record as the agent's end does.
    pub(crate) async fn end_agent(&self, execution: &ExecutionId) {
        self.agents.end(execution);
        let recorded = execution.clone();
        (self.store.write(move |tx| {
            shoal_store::test_support::seeds::ended_execution(tx, &recorded)?;
            Ok(())
        }))
        .await
        .unwrap();
    }

    /// As the daemon saves `entry` of the space `id` for `shoal resume`.
    pub(crate) fn save_entry(
        &self,
        id: &SpaceId,
        entry: shoal_core::execution::recovery::SavedEntry,
    ) {
        let mut saved = self.supplied.recorded.saved.lock().unwrap();
        saved.entry(id.clone()).or_default().push(entry);
    }

    /// As an agent's hooks report the session it continues.
    pub(crate) fn report_session(&self, id: &SpaceId, session: &str) {
        let [(_, execution)] = self.agents.executions(Some(id)).try_into().unwrap();
        let mut sessions = self.supplied.recorded.sessions.lock().unwrap();
        sessions.insert(execution, (id.clone(), session.into()));
    }

    /// As `shoal move -o` does. `file` must not exist, and `unsaved` is the
    /// work the move's end may delete.
    pub(crate) async fn move_to_file(
        &self,
        selector: &SpaceSelector,
        unsaved: crate::removal::UnsavedWork,
        file: PathBuf,
        carrying: &crate::transfer::Carrying,
    ) -> Result<(
        crate::transfer::ExportedSpace,
        crate::removal::RemovalResult,
    )> {
        let ticket = shoal_ids::move_tickets::MoveTicket::generate();
        let packing = crate::spaces::MovePacking {
            unsaved,
            destination: crate::transfer::MoveDestination::File { path: file },
            carrying: carrying.clone(),
            again: false,
            ticket: ticket.clone(),
        };
        let exported = match self
            .spaces
            .export_moving_space(self, selector, packing)
            .await
        {
            Ok(exported) => exported,
            Err(error) => {
                let reason = format!("{error:#}");
                let abandoning = self.spaces.abandon_move(self, selector, &reason, &ticket);
                let _ = abandoning.await;
                return Err(error);
            }
        };
        let removal = (self.spaces)
            .end_moved_space(self, selector, &ticket)
            .await?;
        Ok((exported, removal))
    }

    /// As `shoal restore --from` does, into `repository` or the one with
    /// the package's origin.
    pub(crate) async fn import_file(
        &self,
        repository: Option<&Repository>,
        bytes: &[u8],
        parent: Option<SpaceSelector>,
    ) -> Result<crate::transfer::ImportedPackage> {
        let directory = tempfile::tempdir()?;
        let file = directory.path().join("space.shoal");
        std::fs::write(&file, bytes)?;
        let import = crate::transfer::PackageImport {
            package: crate::transfer::PackageSource::File(file.clone()),
            parent,
            repository: repository.map(|repository| (&repository.id).into()),
            sessions: None,
            claim: crate::transfer::Claim::Plain,
        };
        let input = crate::restore::packages::PackageInput::File(file);
        (self
            .spaces
            .import_package(self, &import, input, Caller::root()))
        .await
    }

    pub(crate) fn report(&self, id: &SpaceId, state: shoal_protocol::state::AgentState) {
        self.agents.report(id, state);
    }

    /// Records a chat in the repository of the workspace `workspace` names,
    /// as a start that reads it does before its agent runs, reading its
    /// worktree.
    pub(crate) async fn reader_of(&self, workspace: &SpaceSelector, name: &str) -> Result<Space> {
        let read = self.spaces.readable_worktree(self, workspace).await?;
        let repository = Some(read.repository_id().into());
        let new = crate::chats::NewSpaceRecord {
            priority: None,
            disposable: false,
            pooled: None,
            name: name.into(),
            agent: "claude".into(),
            mode: crate::model::chat_mode(),
            narrowing: Default::default(),
            origin: None,
            parent: SpaceId::root(),
        };
        let chat = (self
            .spaces
            .record_space_without_worktree(self, repository, new))
        .await?;
        (self
            .spaces
            .read(self, &chat.id, std::slice::from_ref(workspace)))
        .await?;
        self.spaces.space_by_id(&chat.id).await
    }

    /// As `shoal resume` does.
    pub(crate) async fn restore_workspace(
        &self,
        selector: &SpaceSelector,
    ) -> Result<shoal_protocol::model::RestoredSpace> {
        let restored = (self.spaces)
            .restore_space(self, selector, None, Caller::root())
            .await?;
        ensure!(restored.space.worktree().is_some(), "restored no worktree");
        Ok(restored)
    }

    /// Finds a workspace, then a chat, then a removed workspace by its ID,
    /// since a name never selects a space. A name no space has selects
    /// nothing.
    pub(crate) async fn named(&self, name: &str) -> SpaceSelector {
        let spaces = self.spaces.present_spaces(self).await.unwrap();
        let removed = self.spaces.removed_workspaces().await.unwrap();
        let id = (spaces.into_iter())
            .find(|space| space.name == name)
            .map(|space| space.id)
            .or_else(|| {
                (removed.into_iter())
                    .find(|removed| removed.name == name)
                    .map(|removed| removed.space_id)
            })
            .unwrap_or_else(SpaceId::generate);
        SpaceSelector::Id(id)
    }
}

impl Daemon for StandIn {
    fn spaces(&self) -> &Spaces {
        &self.spaces
    }

    fn coordination(&self) -> &Coordination {
        &self.coordination
    }

    fn coordination_daemon(&self) -> &dyn shoal_coordination::daemon::Daemon {
        self
    }

    fn operations(&self) -> &dyn Operations {
        &*self.supplied.operations
    }

    fn items(&self) -> &dyn Items {
        &*self.supplied.items
    }

    fn links(&self) -> &dyn Links {
        &*self.supplied.links
    }

    fn watches(&self) -> &dyn Watches {
        &*self.supplied.watches
    }

    fn assignees(&self) -> &dyn Assignees {
        &*self.supplied.assignees
    }

    fn pull_requests(&self) -> &dyn PullRequests {
        &*self.supplied.pull_requests
    }

    fn merges(&self) -> &dyn Merges {
        &*self.supplied.merges
    }

    fn agents(&self) -> &dyn Agents {
        &*self.supplied.agents
    }

    fn callers(&self) -> &dyn Callers {
        &*self.supplied.callers
    }

    fn queue(&self) -> &dyn Queue {
        &*self.supplied.queue
    }

    fn executions(&self) -> &dyn Executions {
        &*self.supplied.executions
    }

    fn stops(&self) -> &dyn Stops {
        &*self.supplied.stops
    }

    fn places(&self) -> &dyn Places {
        &*self.supplied.places
    }

    fn messages(&self) -> &dyn Messages {
        &*self.supplied.messages
    }

    fn repositories(&self) -> &dyn Repositories {
        &*self.supplied.repositories
    }

    fn syncs(&self) -> &dyn Syncs {
        &*self.supplied.syncs
    }

    fn seeds(&self) -> &dyn Seeds {
        &*self.supplied.seeds
    }

    fn settings(&self) -> &dyn Settings {
        &*self.supplied.settings
    }

    fn config_rejections(&self) -> &dyn ConfigRejections {
        &*self.supplied.config_rejections
    }

    fn hub(&self) -> &dyn Hub {
        &*self.supplied.hub
    }

    fn machines(&self) -> &dyn Machines {
        &*self.supplied.machines
    }

    fn relay(&self) -> &dyn Relay {
        &*self.supplied.relay
    }

    fn claims(&self) -> &dyn Claims {
        &*self.supplied.claims
    }

    fn runner(&self) -> &dyn Runner {
        &*self.supplied.runner
    }

    fn reviews(&self) -> &dyn Reviews {
        &*self.supplied.reviews
    }

    fn gate(&self) -> &dyn Gate {
        &*self.supplied.gate
    }

    fn leases(&self) -> &dyn Leases {
        &*self.supplied.leases
    }

    fn demos(&self) -> &dyn Demos {
        &*self.supplied.demos
    }

    fn usage(&self) -> &dyn Usage {
        &*self.supplied.usage
    }
}

impl shoal_coordination::daemon::Daemon for StandIn {
    fn spaces(&self) -> &dyn shoal_coordination::daemon::Spaces {
        self
    }

    fn holds(&self) -> &dyn shoal_coordination::daemon::Holds {
        self
    }

    fn merges(&self) -> &dyn shoal_coordination::daemon::Merges {
        self
    }

    fn files(&self) -> &dyn shoal_coordination::daemon::Files {
        self
    }

    fn agents(&self) -> &dyn shoal_coordination::daemon::Agents {
        self
    }

    fn messages(&self) -> &dyn shoal_coordination::daemon::Messages {
        &*self.supplied.coordination.messages
    }

    fn queue(&self) -> &dyn shoal_coordination::daemon::Queue {
        &*self.supplied.coordination.queue
    }

    fn callers(&self) -> &dyn shoal_coordination::daemon::Callers {
        &*self.supplied.coordination.callers
    }

    fn hub(&self) -> &dyn shoal_coordination::daemon::Hub {
        &*self.supplied.coordination.hub
    }

    fn relay(&self) -> &dyn shoal_coordination::daemon::Relay {
        &*self.supplied.coordination.relay
    }

    fn repositories(&self) -> &dyn shoal_coordination::daemon::Repositories {
        &*self.supplied.coordination.repositories
    }

    fn settings(&self) -> &dyn shoal_coordination::daemon::Settings {
        &*self.supplied.coordination.settings
    }

    fn gate(&self) -> &dyn shoal_coordination::daemon::Gate {
        &*self.supplied.coordination.gate
    }

    fn links(&self) -> &dyn shoal_coordination::daemon::Links {
        &*self.supplied.coordination.links
    }

    fn entities(&self) -> &dyn shoal_coordination::daemon::Entities {
        &*self.supplied.coordination.entities
    }

    fn coordinators(&self) -> &dyn shoal_daemon_base::notifications::Coordinators {
        self
    }
}

/// A chat `name` in `mode` below `parent`, given no permissions, as a
/// start records it.
fn new_chat(
    name: &str,
    mode: crate::config::modes::ModeName,
    parent: Option<&SpaceId>,
    disposable: bool,
) -> crate::chats::NewSpaceRecord {
    crate::chats::NewSpaceRecord {
        priority: None,
        disposable,
        pooled: None,
        name: name.into(),
        agent: "claude".into(),
        mode,
        narrowing: Default::default(),
        origin: None,
        parent: SpaceId::or_root(parent),
    }
}
