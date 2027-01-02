//! Daemon test fixtures: a [`Manager`] in a temporary state directory,
//! beside the crate's own fixtures, which this module re-exports.
use crate::daemon::scope::Access;
use crate::daemon::scope::Caller;
use rustix::process::{Pid, Signal};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::references::WrittenIn;
use shoal_protocol::threads::ThreadOpening;
use std::{fs, sync::Arc};

pub(crate) use crate::test_support::*;
use crate::{daemon::Manager, paths::Paths};
use shoal_ids::move_tickets::MoveTicket;
use shoal_ids::space_ids::SpaceId;

mod chats;
#[cfg(test)]
pub(crate) mod consumers;
#[cfg_attr(
    not(feature = "test-support"),
    expect(
        dead_code,
        reason = "the overload tests in `shoal-workers` read the rest of it"
    )
)]
pub mod overload;
pub(crate) mod readers;
#[cfg(test)]
pub(crate) mod registering;
pub(crate) mod seeds;

/// Add the remote `origin` at `url`, which no test reaches, and record its
/// default branch `main` at `repo`'s HEAD as a fetch would.
#[cfg(test)]
pub(crate) fn add_origin(repo: &std::path::Path, url: &str) {
    git(repo, &["remote", "add", "origin", url]);
    git(repo, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
    let head = ["refs/remotes/origin/HEAD", "refs/remotes/origin/main"];
    git(repo, &["symbolic-ref", head[0], head[1]]);
}

/// Panics if a cleanup claims to have removed or retained a space, in an alert
/// or in the run it records.
#[cfg(test)]
pub(crate) async fn assert_no_cleanup_outcome(manager: &Manager) {
    use crate::daemon::events::{EventItem, ShoalEventKind};
    use crate::daemon::notifications::AlertKind;
    let notifications = manager.notifications.list(true, 50).await.unwrap();
    let outcomes = [AlertKind::SpaceRemoved, AlertKind::CleanupFailed];
    assert!(
        !(notifications.iter()).any(|notification| outcomes.contains(&notification.kind)),
        "{notifications:?}"
    );
    manager.spaces.record_cleanup_run(None).await;
    let events = manager.space_events(None, 100).await.unwrap();
    assert!(
        !(events.iter()).any(|event| matches!(
            event,
            EventItem::Shoal(event) if event.details.kind == ShoalEventKind::CleanupRan
        )),
        "{events:?}"
    );
}

/// Record the simulator lease `name` of `workspace` on the device `udid`,
/// which `acquirer` acquired, as a simulator demo's preset leases it.
/// Releasing one with a device reads it with simctl.
pub(crate) async fn lease_simulator(
    manager: &Manager,
    workspace: &SpaceId,
    (name, udid): (&str, Option<&str>),
    acquirer: shoal_protocol::acquirers::Acquirer,
) {
    let sim = shoal_protocol::sim::Simulator {
        id: name.into(),
        udid: udid.map(Into::into),
        device: "phone".into(),
        runtime: "ios".into(),
        workspace_id: Some(workspace.clone()),
        last_workspace_id: None,
        lease_name: Some(name.into()),
        reason: None,
        state: shoal_protocol::sim::SimulatorState::Leased,
        last_used: crate::time::UnixTime::now(),
        error: None,
        installed_apps: None,
        acquirer,
    };
    manager.leases.record_simulator(&sim).await.unwrap();
}

/// Import the package `bytes` as `shoal restore --from` asks the daemon to,
/// into `repository` or the one with its origin.
pub async fn import_file(
    manager: &Manager,
    repository: Option<&crate::model::Repository>,
    bytes: &[u8],
) -> anyhow::Result<crate::transfer::ImportedPackage> {
    import_file_as(manager, repository, bytes, Caller::root()).await
}

/// [`import_file`] as `caller` asks for it.
pub async fn import_file_as(
    manager: &Manager,
    repository: Option<&crate::model::Repository>,
    bytes: &[u8],
    caller: &super::scope::Caller,
) -> anyhow::Result<crate::transfer::ImportedPackage> {
    let directory = tempfile::tempdir()?;
    let file = directory.path().join("space.shoal");
    fs::write(&file, bytes)?;
    let import = crate::transfer::PackageImport {
        package: crate::transfer::PackageSource::File(file.clone()),
        parent: None,
        repository: repository.map(|repository| (&repository.id).into()),
        sessions: None,
        claim: crate::transfer::Claim::Plain,
    };
    let input = super::restore::PackageInput::File(file);
    manager
        .spaces
        .import_package(manager, &import, input, caller)
        .await
}

/// Keep the temporary root alive until all manager operations have finished.
/// Its global config removes eligible workspaces on their first sweep, as
/// reopened managers also read; grace period tests set their own.
pub async fn manager() -> (tempfile::TempDir, Arc<Manager>) {
    manager_inheriting(Default::default()).await
}

/// [`manager`] whose process inherited the environment `inherited`.
pub async fn manager_inheriting(
    inherited: shoal_core::env::Environment,
) -> (tempfile::TempDir, Arc<Manager>) {
    crate::daemon::log::install_for_test();
    let root = tempfile::tempdir_in("/tmp").unwrap();
    let paths = Paths::for_test(root.path());
    write_global_config(&paths, "[cleanup]\ngrace_minutes = 0\n");
    let manager = Manager::open(paths, inherited, crate::daemon::Workers::Fake)
        .await
        .unwrap();
    (root, manager)
}

/// The manager a restarted daemon opens on the state of `manager`, which
/// commits nothing more: a store refuses a database that a live store
/// holds.
pub async fn reopen(manager: &Manager) -> Arc<Manager> {
    manager.store.shutdown().await;
    Manager::open(
        manager.paths.clone(),
        Default::default(),
        crate::daemon::Workers::Fake,
    )
    .await
    .unwrap()
}

/// [`manager`] in a home whose name Spotlight indexes, unlike `tempfile`'s
/// `.tmp` directories, so the excluded root layout has something to change.
pub async fn indexed_manager() -> (tempfile::TempDir, Arc<Manager>) {
    let root = tempfile::Builder::new()
        .prefix("indexed")
        .tempdir_in("/tmp")
        .unwrap();
    let paths = Paths::for_test(root.path());
    write_global_config(&paths, "[cleanup]\ngrace_minutes = 0\n");
    let manager = Manager::open(paths, Default::default(), crate::daemon::Workers::Fake)
        .await
        .unwrap();
    (root, manager)
}

/// Start the chat `name` in `mode`, of `repository` or without one, below
/// `parent`, with its agent running as its execution.
pub async fn chat(
    manager: &Arc<Manager>,
    name: &str,
    mode: impl Into<crate::config::modes::ModeName>,
    repository: Option<&crate::model::Repository>,
    parent: Option<&SpaceId>,
) -> crate::model::Space {
    let given = Default::default();
    given_chat(manager, name, mode, repository, parent, given).await
}

/// [`chat`], whose agent `--permission` gives `given`.
pub async fn given_chat(
    manager: &Arc<Manager>,
    name: &str,
    mode: impl Into<crate::config::modes::ModeName>,
    repository: Option<&crate::model::Repository>,
    parent: Option<&SpaceId>,
    given: crate::config::permissions::PermissionsConfig,
) -> crate::model::Space {
    let chat = recorded_chat(manager, name, mode, repository, parent, given).await;
    manager.run_chat_agent(chat, None).await.unwrap()
}

/// [`given_chat`], recorded without starting its agent.
pub(crate) async fn recorded_chat(
    manager: &Manager,
    name: &str,
    mode: impl Into<crate::config::modes::ModeName>,
    repository: Option<&crate::model::Repository>,
    parent: Option<&SpaceId>,
    given: crate::config::permissions::PermissionsConfig,
) -> crate::model::Space {
    let new = crate::daemon::chats::NewSpaceRecord {
        pooled: None,
        disposable: false,
        priority: None,
        name: name.into(),
        agent: "claude".into(),
        mode: mode.into(),
        narrowing: given,
        origin: None,
        parent: SpaceId::or_root(parent),
    };
    let repository = repository.map(|repository| repository.id.clone().into());
    manager
        .spaces
        .record_space_without_worktree(manager, repository, new)
        .await
        .unwrap()
}

/// Save a last session of the space `id`, as an agent that `shoal resume`
/// restores leaves when it stops.
pub(crate) async fn save_last_session(manager: &Manager, id: &SpaceId) {
    save_last_session_of(manager, id, "claude").await;
}

/// The session the agent `agent` last ran in the space `id`.
pub(crate) async fn save_last_session_of(manager: &Manager, id: &SpaceId, agent: &str) {
    let last = crate::execution::recovery::LastSession {
        narrowing: Default::default(),
        mode: "worker".into(),
        model: Default::default(),
        turn: None,
        execution: format!("stopped-{id}").into(),
        agent: agent.into(),
        session: None,
        moved: false,
        copied: None,
        origin: None,
        stop: None,
        converted: false,
        handoff: None,
        restart: None,
    };
    manager
        .agents
        .save_last_session(manager, id, last)
        .await
        .unwrap();
}

/// The last sessions the space `id` keeps.
pub async fn last_sessions(
    manager: &Manager,
    id: &SpaceId,
) -> Vec<crate::execution::recovery::LastSession> {
    let saved = manager.agents.saved_entries(id).await.unwrap();
    (saved.into_iter())
        .filter_map(|entry| match entry.value {
            crate::execution::recovery::SavedValue::LastSession(last) => Some(*last),
            _ => None,
        })
        .collect()
}

/// Record a connected execution `id` of the space `space` whose wrapper
/// stops with the daemon, as a setup's or a merge's does.
pub(crate) async fn stopping_with_daemon(manager: &Manager, id: &str, space: &SpaceId) {
    use shoal_agents::executions::registrations::{self, Registration};
    let (id, space) = (id.to_owned(), space.clone());
    (manager.store)
        .write(move |tx| {
            let state = crate::state::ExecutionState::Running;
            shoal_store::test_support::seeds::bare_execution(tx, &id, &space, state)?;
            let registration = Registration {
                stops_with_daemon: true,
                ..Registration::default()
            };
            registrations::record(tx, &id.as_str().into(), registration);
            Ok(())
        })
        .await
        .unwrap();
}

/// Discard the stopped agent of the space `id`, as
/// `shoal restore --discard-agent` does.
pub(crate) async fn discard_agent(manager: &Manager, id: &SpaceId) {
    (manager.agents)
        .discard_space_agent(
            manager,
            &shoal_protocol::space_names::SpaceSelector::id(id),
            None,
        )
        .await
        .unwrap();
}

/// Run a tracked agent in `workspace`, which coordinates the spaces below
/// it; the execution it runs as.
pub(crate) async fn track_agent(
    manager: &Manager,
    workspace: &crate::model::Workspace,
) -> shoal_ids::execution_ids::ExecutionId {
    let execution = manager
        .agents
        .begin_execution(
            manager,
            workspace.id.as_str(),
            None,
            crate::daemon::executions::ExecutionKind::Command,
            Caller::root(),
        )
        .await
        .unwrap();
    let id = execution.plan.id.clone();
    manager
        .agents
        .track_agent(
            manager,
            &id,
            &shoal_protocol::executions::TrackedAgent::named("claude"),
            &workspace.id,
            &workspace.name,
            false,
            std::time::Duration::ZERO,
        )
        .await;
    let working = crate::state::AgentState::Working;
    (manager.agents.set_agent_state(
        manager,
        &shoal_protocol::space_names::SpaceSelector::id(&workspace.id),
        working,
        Some(id.clone()),
        None,
    ))
    .await
    .unwrap();
    id
}

/// Keep `session` as the one the agent running in the space `id` reported,
/// as its hooks' report with its execution keeps it, leaving its turn state
/// as it is.
pub async fn report_session(manager: &Manager, id: &SpaceId, session: &str) {
    let executions = manager.spaces.workspace_executions(id).await.unwrap();
    let mut agents = executions
        .iter()
        .filter(|execution| execution.agent.is_some());
    let (Some(execution), None) = (agents.next(), agents.next()) else {
        panic!("one execution runs the agent: {executions:?}");
    };
    (manager
        .agents
        .seed_reported_session(manager, id, &execution.id, session))
    .await
    .unwrap();
}

/// Run a sleep as the process of the agent running in the space `id`,
/// recorded as the child of its execution, which a stop of it signals.
pub async fn agent_process(manager: &Manager, id: &SpaceId) -> ProcessGroup {
    let process = ProcessGroup::spawn(std::process::Command::new("sleep").arg("600"));
    let executions = manager.spaces.workspace_executions(id).await.unwrap();
    let [execution] = executions.as_slice() else {
        panic!("one execution runs the agent: {executions:?}");
    };
    let child = crate::process::identity::capture(process.id()).unwrap();
    (manager
        .agents
        .record_execution_child(execution.id.clone(), child, process.id()))
    .await
    .unwrap();
    process
}

/// Create the workspace `name` of `repository` below `parent`, recording
/// `mode` as its agent's.
pub async fn workspace_below(
    manager: &Manager,
    repository: &crate::model::Repository,
    name: &str,
    parent: &SpaceId,
    mode: Option<crate::config::modes::ModeName>,
) -> crate::model::Workspace {
    let new = crate::daemon::workspace::NewWorkspace {
        parent: parent.clone(),
        ..Default::default()
    };
    let workspace = manager
        .spaces
        .create_workspace_with(manager, &repository.id, name.into(), None, new)
        .await
        .unwrap();
    let id = workspace.id.clone();
    manager
        .store
        .write(move |db| shoal_spaces::spaces::records::set_mode(db, &id, mode))
        .await
        .unwrap();
    workspace
}

/// The workspace `name` of `repository` below `parent`, its agent working
/// in `mode`.
pub async fn working_below(
    manager: &Manager,
    repository: &crate::model::Repository,
    name: &str,
    parent: &SpaceId,
    mode: impl Into<crate::config::modes::ModeName>,
) -> crate::model::Workspace {
    let workspace = workspace_below(manager, repository, name, parent, Some(mode.into())).await;
    let selector = shoal_protocol::space_names::SpaceSelector::id(&workspace.id);
    let working = crate::state::AgentState::Working;
    (manager
        .agents
        .set_agent_state(manager, &selector, working, None, None))
    .await
    .unwrap();
    workspace
}

/// Replace the global config with `text` and reload it.
pub async fn configure(manager: &Manager, text: &str) {
    write_global_config(&manager.paths, text);
    manager.reload_config().await.unwrap();
}

/// Make the daemon the hub, with the chat `away`, number 90, below
/// `parent`, on its offline member machine `desk`.
pub async fn away_on_offline_machine(manager: &Manager, parent: Option<&SpaceId>) {
    away_with_worktree_on_offline_machine(manager, parent, false).await;
}

/// [`away_on_offline_machine`], with `away` owning a worktree as
/// `worktree` says.
pub async fn away_with_worktree_on_offline_machine(
    manager: &Manager,
    parent: Option<&SpaceId>,
    worktree: bool,
) {
    configure(manager, "[machine.hub]\nenabled = true\n").await;
    let away = serde_json::json!({
        "name": "away", "worktree": worktree.then(|| serde_json::json!({})),
        "status": "working", "agent": true, "parent": SpaceId::or_root(parent),
    });
    (manager.store)
        .write(move |tx| {
            let key = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
            shoal_hub::test_support::record_machine(tx, "desk", key)?;
            shoal_hub::test_support::record_listed_space(tx, "desk", ("away", 90), &away)
        })
        .await
        .unwrap();
}

/// The requests the hub holds for offline machines, as their JSON.
pub async fn held_calls(manager: &Manager) -> Vec<String> {
    let held = shoal_hub::test_support::held_calls(&manager.store.state());
    (held.iter())
        .map(|(_, call)| serde_json::to_value(call).unwrap().to_string())
        .collect()
}

impl Manager {
    /// Create the workspace `name` of `repository` on a new branch from
    /// `base`, with an optional Git profile and path.
    pub async fn create_workspace(
        &self,
        repository: impl Into<crate::repository::Selector>,
        name: String,
        base: Option<String>,
        git_profile: Option<&str>,
        path: Option<std::path::PathBuf>,
    ) -> anyhow::Result<crate::model::Workspace> {
        let new = crate::daemon::workspace::NewWorkspace {
            git_profile,
            path,
            ..Default::default()
        };
        self.spaces
            .create_workspace_with(self, repository, name, base, new)
            .await
    }

    /// Open the removed workspace `selector` names again for the user, as
    /// `shoal resume` does.
    pub async fn restore_workspace(
        &self,
        selector: &shoal_protocol::space_names::SpaceSelector,
    ) -> anyhow::Result<crate::model::RestoredSpace> {
        let restored = (self.spaces)
            .restore_space(self, selector, None, Caller::root())
            .await?;
        anyhow::ensure!(restored.space.worktree().is_some(), "restored no worktree");
        Ok(restored)
    }

    /// The selector of the space named `name`, as tests name the spaces
    /// they make: a workspace, a chat, else a removed workspace, by its ID,
    /// since a name never selects one. A name no space has selects nothing.
    pub async fn named(&self, name: &str) -> shoal_protocol::space_names::SpaceSelector {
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
        shoal_protocol::space_names::SpaceSelector::Id(id)
    }

    /// The ID of the queue entry named `name`, as tests name the entries
    /// they queue, since a name never selects one, else the ID of the space
    /// of that name, whose agents a queue command may act on.
    pub async fn queued(&self, name: &str) -> String {
        let entries = self.agents.queue_entries(self).await.unwrap();
        match entries.into_iter().find(|entry| entry.name == name) {
            Some(entry) => entry.id.to_string(),
            None => self.named(name).await.to_string(),
        }
    }

    /// Write the repository's local config file, or remove it for `None`.
    pub async fn write_local_config(
        &self,
        id: &RepositoryId,
        toml: Option<String>,
    ) -> anyhow::Result<std::path::PathBuf> {
        let path = self.repositories.local_config_path(id).await?;
        match toml {
            Some(text) => {
                crate::config::repo::parse(&text)?;
                fs::create_dir_all(path.parent().unwrap())?;
                fs::write(&path, text)?;
            }
            None => match fs::remove_file(&path) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                    return Err(error.into());
                }
                _ => {}
            },
        }
        Ok(path)
    }
}

/// The names of the spaces a message's result lists, as tests compare them.
/// A process of the space `selector` names by its ID, as alerts it sends
/// come from it.
pub(crate) fn caller_in(
    selector: &shoal_protocol::space_names::SpaceSelector,
) -> crate::daemon::scope::Caller {
    let shoal_protocol::space_names::SpaceSelector::Id(id) = selector else {
        panic!("a test names the sending space by its ID: {selector}");
    };
    crate::daemon::scope::Caller {
        space_id: id.clone(),
        execution: None,
        granted: None,
        access: Access::Full,
        vouched: None,
        device: None,
    }
}

/// A process of a space on another machine, which vouches for it with the
/// request it forwards: its scope reaches every space, and its permissions
/// are those of the space `like` here but its `admin` permission, `admin`.
pub(crate) async fn vouched_admin(
    manager: &Manager,
    like: &SpaceId,
    admin: shoal_protocol::config::permissions::Acting,
) -> crate::daemon::scope::Caller {
    use shoal_protocol::{config::permissions::PermissionsConfig, hub::routing::VouchedSpace};
    let permissions = manager
        .coordination
        .space_permissions(manager, like, None)
        .await
        .unwrap();
    let admin = PermissionsConfig {
        admin: Some(admin),
        ..Default::default()
    };
    let space = SpaceId::generate();
    let vouched = VouchedSpace {
        space: space.clone(),
        reads_every_space: true,
        controls_every_space: true,
        permissions: permissions.given(&admin),
        granted: None,
        read_only: false,
        priority: shoal_protocol::priority::Priority::NORMAL,
        agent: None,
        chat_modes: Vec::new(),
    };
    crate::daemon::scope::Caller {
        space_id: space,
        execution: None,
        granted: None,
        access: Access::Full,
        vouched: Some(Arc::new(vouched)),
        device: None,
    }
}

/// Have the space `id` ask `text` in a question thread it opens with its
/// coordinator, else the user, as its agent does with `shoal thread open`
/// and `shoal send`.
pub(crate) async fn ask(
    manager: &Manager,
    id: &shoal_ids::space_ids::SpaceId,
    text: &str,
) -> shoal_protocol::threads::Thread {
    use shoal_protocol::threads::{NewPost, ThreadKind, ThreadNumber};
    let caller = caller_in(&shoal_protocol::space_names::SpaceSelector::id(id));
    let thread = (manager.coordination.open_thread(
        manager,
        &caller,
        ThreadOpening::named(text),
        Some(ThreadKind::Question),
        None,
        &WrittenIn::HERE,
    ))
    .await
    .unwrap();
    let post = NewPost {
        text: text.into(),
        ..NewPost::default()
    };
    let number = ThreadNumber::Full(thread.number);
    (manager.coordination.post_to_thread(
        manager,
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

/// Have the user reply `text` in the thread `number`, as the holder.
pub(crate) async fn answer(
    manager: &Manager,
    number: crate::daemon::item_numbers::ItemNumber,
    text: &str,
) -> shoal_protocol::threads::Thread {
    use shoal_protocol::threads::{NewPost, ThreadNumber};
    let post = NewPost {
        text: text.into(),
        ..NewPost::default()
    };
    (manager.coordination.post_to_thread(
        manager,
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

/// A pending request of `space`, stored under `key`, to take an action.
pub(crate) fn action_request(
    space: &shoal_ids::space_ids::SpaceId,
    key: &str,
) -> shoal_protocol::approvals::ApprovalRequest {
    use shoal_daemon_base::approval_requests::ApprovalRequestExt as _;
    use shoal_protocol::approvals::{ActionSpecification, ApprovalRequest, Specification, Target};
    let mut request = ApprovalRequest::new(
        space,
        Target::Action(shoal_protocol::config::permissions::PermissionKey::Admin),
        key,
        Specification::Action(ActionSpecification::named(key)),
        shoal_protocol::config::repo::Lifetime::Workspace,
        Some("a test asks"),
    );
    request.key = key.into();
    request
}

/// The names of the spaces an alert reached, in order.
pub fn names(spaces: &[shoal_protocol::alerts::ReachedSpace]) -> Vec<&str> {
    let mut names: Vec<&str> = (spaces.iter())
        .map(|reached| reached.space.name.as_str())
        .collect();
    names.sort_unstable();
    names
}

/// A process of `chat` outside its executions, as an agent Shoal did not
/// start under a wrapper is, with the chat's identity, in its temporary
/// directory, which ties it to the chat where a platform binary hides that
/// identity. This test, which runs the daemon, did not start it, so it is
/// not the daemon's own. Its ID, which [`ended`] waits on.
pub async fn chat_process(manager: &Manager, chat: &crate::model::Space) -> u32 {
    let repository = manager
        .spaces
        .space_repository(manager, chat)
        .await
        .unwrap();
    let directory = manager
        .spaces
        .space_tmp_dir(repository.as_ref(), chat)
        .unwrap();
    let output = unmarked("sh")
        .args(["-c", "sleep 6021 </dev/null >/dev/null 2>&1 & echo $!"])
        .env(crate::env::SPACE, &chat.id)
        .current_dir(directory.unwrap())
        .output()
        .unwrap();
    String::from_utf8(output.stdout)
        .unwrap()
        .trim()
        .parse()
        .unwrap()
}

/// Whether the process `pid` ends within a hang guard.
pub fn ended(pid: u32) -> bool {
    let pid = i32::try_from(pid).ok().and_then(Pid::from_raw);
    let pid = pid.expect("a process ID");
    let guard = shoal_core::test_support::stalls::HangGuard::start(
        shoal_core::test_support::stalls::HANG_LIMIT,
    );
    while rustix::process::test_kill_process(pid).is_ok() {
        if guard.expired() {
            let _ = rustix::process::kill_process(pid, Signal::KILL);
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    true
}

/// The launches the daemon of `manager` queued in its chats, oldest first,
/// as their plans hold them, while they wait or start.
#[cfg_attr(
    not(feature = "test-support"),
    expect(dead_code, reason = "the launch tests in `shoal-client` read it")
)]
pub async fn chat_launches(manager: &Manager) -> Vec<crate::protocol::operations::QueuedLaunch> {
    let planned = |entry: shoal_agents::queue::store::Entry<'_>| {
        crate::daemon::agent_queue::store::queued_start(entry.queued)
    };
    let state = manager.store.state();
    let starts = shoal_agents::queue::store::seeds::chat_launches(&state, planned).unwrap();
    starts.into_iter().map(|start| start.launch).collect()
}

/// The start the launch `entry` of the daemon of `manager` plans, while
/// it waits or starts.
#[cfg(test)]
pub(crate) async fn planned_start(
    manager: &Manager,
    entry: &shoal_ids::queue_entry_ids::QueueEntryId,
) -> crate::model::QueuedStart {
    let state = manager.store.state();
    let planned = |entry: shoal_agents::queue::store::Entry<'_>| {
        crate::daemon::agent_queue::store::queued_start(entry.queued)
    };
    shoal_agents::queue::store::seeds::entry(&state, entry.as_str(), planned)
        .unwrap()
        .unwrap()
}

/// Move the space `selector` names, with the spaces below it that
/// `carrying` carries, to the new file `file`, as `shoal move -o` does:
/// pack it, letting its end delete the `unsaved` work, then end it here,
/// or forget the move when packing fails.
pub async fn move_to_file(
    manager: &Manager,
    selector: &shoal_protocol::space_names::SpaceSelector,
    unsaved: crate::removal::UnsavedWork,
    file: std::path::PathBuf,
    carrying: &crate::transfer::Carrying,
) -> anyhow::Result<(
    crate::transfer::ExportedSpace,
    crate::removal::RemovalResult,
)> {
    let ticket = shoal_ids::move_tickets::MoveTicket::generate();
    let packing = crate::daemon::spaces::MovePacking {
        unsaved,
        destination: crate::transfer::MoveDestination::File { path: file },
        carrying: carrying.clone(),
        again: false,
        ticket: ticket.clone(),
    };
    let packing = manager
        .spaces
        .export_moving_space(manager, selector, packing);
    let exported = match packing.await {
        Ok(exported) => exported,
        Err(error) => {
            let reason = format!("{error:#}");
            let _ = manager
                .spaces
                .abandon_move(manager, selector, &reason, &ticket)
                .await;
            return Err(error);
        }
    };
    let removal = (manager.spaces)
        .end_moved_space(manager, selector, &ticket)
        .await?;
    Ok((exported, removal))
}

/// The ID of an operation that moves the space `id`, which the daemon
/// counts as a worker it started, for a test that takes its steps itself.
#[cfg_attr(
    not(feature = "test-support"),
    expect(dead_code, reason = "the move tests in `shoal-workers` read it")
)]
pub fn move_worker(manager: &Manager, id: &SpaceId) -> String {
    let kind = crate::protocol::operations::OperationKind::Move;
    manager.operations.running_for_test(id.clone(), kind)
}

/// Record the move of the space `id` to `destination` under `ticket`, and
/// write its package, as a worker the daemon started would.
#[cfg_attr(
    not(feature = "test-support"),
    expect(dead_code, reason = "the move tests in `shoal-workers` read it")
)]
pub async fn export_moving(
    manager: &Manager,
    id: &SpaceId,
    (destination, ticket): (crate::transfer::MoveDestination, MoveTicket),
) {
    let packing = crate::daemon::spaces::MovePacking {
        unsaved: Default::default(),
        destination,
        carrying: Default::default(),
        again: false,
        ticket,
    };
    let selector = shoal_protocol::space_names::SpaceSelector::id(id);
    (manager.spaces)
        .export_moving_space(manager, &selector, packing)
        .await
        .unwrap();
}

/// The alert numbered `id` that `manager` keeps, as a request names it.
pub async fn marked(manager: &Manager, id: i64) -> shoal_protocol::alerts::MarkedAlert {
    shoal_daemon_base::alerts::marked(&manager.store.state(), id).unwrap()
}

/// Record that `workspace` becomes `chat` once its agent's turn ends.
pub(crate) async fn record_chat_conversion(
    manager: &Manager,
    workspace: &crate::model::Workspace,
    chat: crate::daemon::conversions::pending::ConvertedChat,
) {
    let (id, pending) = (
        workspace.id.clone(),
        crate::daemon::conversions::Pending::Chat(crate::daemon::conversions::pending::ToChat {
            chat: Box::new(chat),
            held: false,
            leaving: None,
        }),
    );
    (manager.store)
        .write(move |tx| crate::daemon::conversions::pending::record(tx, &id, &pending))
        .await
        .unwrap();
}
