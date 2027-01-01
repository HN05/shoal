use shoal_core::test_support::{stalls::guard, steps::Steps};
use std::{
    fs::{self, OpenOptions},
    future::Future,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use tokio::{net::UnixListener, task::JoinSet};

use super::{install_test_script, manager, repository};
use crate::daemon::{Manager, Server, connections, notifications::AlertKind, serve, store};
use crate::execution::recovery::Record;
use crate::model::Execution;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;

/// Turns disk protection off: no monitor runs here to publish the reading that
/// restores wait for.
pub async fn configure_fixture(manager: &Manager, text: &str) {
    configure_limits(manager, text, "enabled = false\n").await;
}

pub async fn configure_disk_fixture(manager: &Manager, text: &str) {
    configure_limits(manager, text, "enabled = true\n").await;
}

async fn configure_limits(manager: &Manager, text: &str, disk: &str) {
    super::configure(
        manager,
        &format!("{text}\n[machine]\nmax_heavy_agents = 1000\n[machine.overload.disk]\n{disk}"),
    )
    .await;
}

pub struct FixtureRoot {
    _root: tempfile::TempDir,
    _process_file_guard: std::fs::File,
}

pub fn output(ws: &crate::model::Workspace, gib: u64) -> PathBuf {
    let file = ws.path.join("out/extra");
    fs::write(&file, vec![1; 4 << 20]).unwrap();
    link_output(&file, gib);
    file
}

// The estimate counts each path, so hard links keep a GiB-sized test small.
pub(crate) fn link_output(file: &Path, gib: u64) {
    let dir = file.parent().unwrap();
    let bytes = file.metadata().unwrap().blocks() * 512;
    for index in 1..(gib << 30).div_ceil(bytes) {
        fs::hard_link(file, dir.join(index.to_string())).unwrap();
    }
}

pub type Fixture = (
    FixtureRoot,
    Arc<Manager>,
    crate::model::Workspace,
    tokio::task::JoinHandle<()>,
);

pub async fn fixture() -> Fixture {
    fixture_reporting(&Steps::unwatched()).await
}

pub async fn fixture_reporting(steps: &Steps) -> Fixture {
    workspace_fixture(false, steps).await
}

pub async fn seeded_fixture() -> Fixture {
    workspace_fixture(true, &Steps::unwatched()).await
}

pub const FIXTURE_LOCK: &str = "shoal-overload-tests.lock";

async fn workspace_fixture(seed: bool, steps: &Steps) -> Fixture {
    // Native ownership scans cover the whole process table. Another fixture's
    // terminating process may have an unreadable environment before it
    // disappears, so fixtures take turns through a file lock, which tests in
    // other processes see too.
    let process_file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(std::env::temp_dir().join(FIXTURE_LOCK))
        .unwrap();
    steps.reach("waiting for the fixture lock");
    let process_file_guard = tokio::task::spawn_blocking({
        let process_file = process_file;
        move || {
            process_file.lock().unwrap();
            process_file
        }
    })
    .await
    .unwrap();
    steps.reach("opening the manager");
    let (root, manager) = manager().await;
    steps.reach("registering the repository");
    let repo = if seed {
        super::seeds::output_seed(&manager, root.path()).await
    } else {
        let repo = repository(root.path(), "repo");
        manager
            .repositories
            .register(repo.to_str().unwrap().into(), None, None)
            .await
            .unwrap()
    };
    steps.reach("configuring the daemon");
    configure_fixture(&manager, "[cleanup]\ngrace_minutes = 0").await;
    steps.reach("creating the workspace");
    let workspace = manager
        .create_workspace(&repo.id, "load".into(), None, None, None)
        .await
        .unwrap();
    let script = workspace.path.join("resume.sh");
    install_test_script(&script, "#!/bin/sh\nprintf restored > restored\n");
    use std::io::Write;
    let mut config = OpenOptions::new()
        .create(true)
        .append(true)
        .open(workspace.path.join(".shoal.toml"))
        .unwrap();
    writeln!(
        config,
        "[agents.profiles.fixture]\nresume_command = ['./resume.sh']"
    )
    .unwrap();
    let serving = serve_fixture(manager.clone());
    (
        FixtureRoot {
            _root: root,
            _process_file_guard: process_file_guard,
        },
        manager,
        workspace,
        serving,
    )
}

pub fn serve_fixture(manager: Arc<Manager>) -> tokio::task::JoinHandle<()> {
    let _ = fs::remove_file(&manager.paths.socket);
    let listener = UnixListener::bind(&manager.paths.socket).unwrap();
    let server = Server {
        manager,
        started: Instant::now(),
        managed: false,
        mismatches: Arc::new(crate::daemon::protocol_mismatch::Mismatches::new(
            None, false,
        )),
        exit: tokio::sync::mpsc::channel(1).0,
        capacity: Arc::new(connections::Capacity::new(128, 128)),
    };
    tokio::spawn(async move {
        let mut clients = JoinSet::new();
        let manager = server.manager.clone();
        clients.spawn(async move {
            crate::daemon::queued_starts::run(manager.agents.clone(), manager).await;
            Ok(())
        });
        loop {
            tokio::select! {
                accepted = connections::accept(&listener) => {
                    let stream = accepted.unwrap();
                    let server = server.clone();
                    let operation = server.manager.gates.owned_operation().await;
                    clients.spawn(async move { serve(stream, server, operation).await });
                }
                Some(result) = clients.join_next(), if !clients.is_empty() => {
                    if let Err(error) = result.unwrap() {
                        eprintln!("fixture server failed: {error:#}");
                    }
                }
            }
        }
    })
}

pub async fn chat_fixture(
    manager: &Manager,
    workspace: &crate::model::Workspace,
) -> (crate::model::Space, PathBuf) {
    let repository = workspace.repository_id().clone();
    let checkout = (manager.repositories.repository(repository.clone()))
        .await
        .unwrap()
        .path;
    install_test_script(
        checkout.join("resume.sh"),
        "#!/bin/sh\nprintf restored > restored\n",
    );
    fs::write(
        checkout.join(".shoal.toml"),
        "[agents.profiles.fixture]\nresume_command = ['./resume.sh']\n",
    )
    .unwrap();
    let new = crate::daemon::chats::NewSpaceRecord {
        pooled: None,
        disposable: false,
        name: "talk".into(),
        agent: "fixture".into(),
        mode: crate::model::chat_mode(),
        narrowing: Default::default(),
        origin: None,
        parent: SpaceId::root(),
        priority: None,
    };
    let chat =
        (manager
            .spaces
            .record_space_without_worktree(manager, Some(repository.into()), new))
        .await
        .unwrap();
    (chat, checkout)
}

#[derive(Clone, Copy)]
pub struct Site<'a> {
    pub id: &'a SpaceId,
    pub dir: &'a Path,
}

impl<'a> From<&'a crate::model::Workspace> for Site<'a> {
    fn from(workspace: &'a crate::model::Workspace) -> Self {
        Self {
            id: &workspace.id,
            dir: &workspace.path,
        }
    }
}

#[track_caller]
pub fn wait_started<'a>(
    manager: &'a Manager,
    site: impl Into<Site<'a>>,
) -> impl Future<Output = ()> + 'a {
    wait_launched(manager, site.into(), "started", 1)
}

/// The marker alone can appear before the wrapper's start report is recorded,
/// and a stop sent then reaches an execution whose launch is unproven.
#[track_caller]
pub fn wait_launched<'a>(
    manager: &'a Manager,
    site: impl Into<Site<'a>>,
    marker: &'a str,
    executions: usize,
) -> impl Future<Output = ()> + 'a {
    let site = site.into();
    guard("the launch's executions", async move {
        loop {
            let id = site.id.clone();
            let recorded = manager
                .store
                .write(move |db| {
                    Ok(store::executions(&db.state(), &id)?
                        .iter()
                        .filter(|record| record.group_id.is_some())
                        .count())
                })
                .await
                .unwrap();
            if site.dir.join(marker).is_file() && recorded >= executions {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
}

#[track_caller]
pub fn wait_paused<'a>(
    manager: &'a Manager,
    site: impl Into<Site<'a>>,
) -> impl Future<Output = ()> + 'a {
    let site = site.into();
    guard("the pause", async move {
        loop {
            let id = site.id.clone();
            let paused = manager
                .store
                .write(move |db| {
                    Ok(store::executions(&db.state(), &id)?
                        .iter()
                        .any(|record| record.wrapper.is_some() && record.group_id.is_none()))
                })
                .await
                .unwrap();
            if paused {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
}

pub async fn report_session(manager: &Manager, workspace: &crate::model::Workspace, session: &str) {
    let execution = manager
        .spaces
        .inspect_workspace(manager, &SpaceSelector::id(&workspace.id))
        .await
        .unwrap()
        .executions[0]
        .id
        .clone();
    manager
        .agents
        .set_agent_state(
            manager,
            &SpaceSelector::id(&workspace.id),
            crate::state::AgentState::Idle,
            Some(execution),
            Some(session.into()),
        )
        .await
        .unwrap();
}

pub async fn store_reaches(manager: &Manager, mut reached: impl AsyncFnMut() -> bool) {
    let mut changed = shoal_store::test_support::watches::Commits::new(&manager.store);
    guard("the store's state", async {
        while !reached().await {
            changed.next().await;
        }
    })
    .await;
}

pub async fn record_group(
    manager: &Manager,
    workspace: &crate::model::Workspace,
    group: Option<u32>,
) {
    let id = workspace.id.clone();
    manager
        .store
        .write(move |db| {
            for execution in shoal_store::executions(&db.state(), &id)? {
                shoal_agents::executions::records::update(db, &execution.id, |record| {
                    record.group_id = group
                });
            }
            Ok(())
        })
        .await
        .unwrap();
}

pub async fn execution_agent(manager: &Manager, id: ExecutionId) -> Option<crate::agent::Agent> {
    manager
        .store
        .write(move |db| Ok(crate::daemon::executions::execution_agent(&db.state(), &id)))
        .await
        .unwrap()
}

pub async fn restart(manager: &Manager) -> Arc<Manager> {
    let reopened = super::reopen(manager).await;
    reopened.spaces.interrupted_operations().await.unwrap();
    reopened
}

pub async fn executions(manager: &Manager, workspace: &crate::model::Workspace) -> Vec<Execution> {
    manager
        .spaces
        .inspect_workspace(manager, &SpaceSelector::id(&workspace.id))
        .await
        .unwrap()
        .executions
}

pub async fn record(manager: &Manager, id: &ExecutionId) -> Option<Record> {
    manager.agents.saved_record(id).await
}

pub async fn blocked(manager: &Manager) -> Vec<String> {
    manager
        .notifications
        .list(false, 50)
        .await
        .unwrap()
        .into_iter()
        .filter(|notification| notification.kind == AlertKind::RecoveryBlocked)
        .map(|notification| notification.message)
        .collect()
}
