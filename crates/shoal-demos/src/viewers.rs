//! A viewer carries the demo's execution's marker, so stopping, removal and
//! recovery stop it with the demo's other processes.
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    ffi::OsString,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, Mutex},
    time::Duration,
};

use anyhow::{Context as _, Result};
use rustix::process::{Pid, Signal, kill_process_group};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_core::config::repo::ConflictPolicy;
use shoal_daemon_base::callers::Caller;
use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::demos::Running;
use shoal_store::kinds::{OnRemove, Reference};
use shoal_store::{Key, State};
use tokio::{
    net::TcpStream,
    process::{Child, Command},
    sync::Mutex as AsyncMutex,
    time::Instant,
};

use crate::records::DemoKind;
use crate::{
    Demos,
    daemon::{Daemon, Joining, Reserved},
    env, log,
    model::{ExecutionSpace, PortRequest},
    paths::{Paths, StateFiles as _},
    process::identity::{self as process, Identity, IdentityExt as _},
    refusal::{Reason, Refusal},
};

shoal_store::stored_record! {
    pub(crate) ViewerKind(StoredViewer) kind demo_viewers {
        const REFERENCES: &'static [Reference<StoredViewer>] = &[Reference::kind::<DemoKind>(
            "demo",
            |viewer| Some(Key::new(viewer.execution_id.as_str())),
            OnRemove::Cascade,
        )];

        fn key(viewer: &StoredViewer) -> Key {
            Key::new(viewer.execution_id.as_str())
        }
    }
    schema = crate::SCHEMA;
    writer = ViewerWriter;
    samples = tests::viewers();
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredViewer {
    execution_id: ExecutionId,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    serving: bool,
    port: u16,
    process: Identity,
}

pub(crate) const START_POLL: Duration = Duration::from_millis(100);
const START_LIMIT: Duration = Duration::from_secs(60);
/// macOS drops a connection to a port bound without listening, which would
/// hold the check for over a minute.
const PROBE_LIMIT: Duration = Duration::from_secs(1);
const GROUP_SETTLE_POLLS: u32 = 50;
const ERROR_LINES: usize = 10;
const ERROR_BYTES: u64 = 4096;
const SERVE_SIM: (&str, &str) = ("serve-sim", "npm install -g serve-sim");

#[derive(Default)]
pub(crate) struct Viewers {
    /// Two opens of one demo start one viewer.
    starts: Locks,
    /// Held from a viewer's spawn until its record commits, and while the
    /// demo's survivors stop, so they never include an unrecorded viewer.
    spawns: Locks,
}

type Locks = Mutex<HashMap<ExecutionId, Arc<AsyncMutex<()>>>>;

pub struct Viewer {
    pub port: u16,
    pub process: Identity,
    pub serving: bool,
}

impl Viewers {
    pub(crate) fn spawn_lock(&self, execution: &ExecutionId) -> Arc<AsyncMutex<()>> {
        lock(&self.spawns, execution)
    }

    pub(crate) fn end(&self, execution: &ExecutionId) {
        for locks in [&self.starts, &self.spawns] {
            let mut locks = locks.lock().unwrap_or_else(|error| error.into_inner());
            locks.remove(execution);
        }
    }
}

fn lock(locks: &Locks, execution: &ExecutionId) -> Arc<AsyncMutex<()>> {
    let mut locks = locks.lock().unwrap_or_else(|error| error.into_inner());
    locks.entry(execution.clone()).or_default().clone()
}

impl Demos {
    pub async fn open_viewer(
        &self,
        daemon: &dyn Daemon,
        demo: &Running,
        caller: &Caller,
    ) -> Result<u16> {
        let name = &demo.launch.name;
        if demo.launch.viewer_command.is_none() {
            let message =
                format!("demo {name} has its viewer turned off; open it on its own machine");
            return Err(Refusal::new(Reason::NotReady, message).into());
        }
        let start = lock(&self.viewers.starts, &demo.execution_id);
        let _starting = start.lock().await;
        if let Some(port) = self.reuse_recorded_viewer(demo).await? {
            return Ok(port);
        }
        // Reserve first, so the environment exports the port.
        let port = reserve_viewer_port(daemon, demo, caller).await?;
        refuse_occupied(port, &demo.launch.name).await?;
        let place = self.viewer_place(daemon, demo).await?;
        let starting = (self.spawn_recorded_viewer(daemon, demo, port, &place)).await?;
        let process = starting.process.clone();
        if let Err(error) = starting.serve(port).await {
            self.forget_viewer(&demo.execution_id).await;
            return Err(error);
        }
        self.record_serving(
            &demo.execution_id,
            Viewer {
                port,
                process,
                serving: true,
            },
        )
        .await?;
        Ok(port)
    }

    async fn spawn_recorded_viewer(
        &self,
        daemon: &dyn Daemon,
        demo: &Running,
        port: u16,
        place: &Place,
    ) -> Result<Starting> {
        let spawning = self.viewers.spawn_lock(&demo.execution_id);
        let _spawning = spawning.lock().await;
        let execution = daemon.executions().execution(&demo.execution_id).await?;
        if execution.is_some_and(|execution| execution.state.completing()) {
            let message = format!("demo {} is stopping", demo.launch.name);
            return Err(Refusal::new(Reason::NotReady, message).into());
        }
        let starting = Starting::spawn(demo, port, place)?;
        let viewer = Viewer {
            port,
            process: starting.process.clone(),
            serving: false,
        };
        if let Err(error) = self.record_viewer(&demo.execution_id, &viewer).await {
            starting.stop().await;
            return Err(error);
        }
        Ok(starting)
    }

    async fn await_recorded_viewer(&self, demo: &Running, viewer: Viewer) -> Result<()> {
        let tool = demo.launch.viewer(None).map(|viewer| viewer.tool);
        let program = tool.as_deref().unwrap_or("the viewer");
        let exited = || Ok((!runs(&viewer.process)).then(|| "exited".to_owned()));
        if let Err(error) = await_port(viewer.port, program, exited).await {
            self.retire_viewer(demo, &viewer).await?;
            return Err(error);
        }
        self.record_serving(&demo.execution_id, viewer).await
    }

    async fn record_serving(&self, execution: &ExecutionId, viewer: Viewer) -> Result<()> {
        let serving = Viewer {
            serving: true,
            ..viewer
        };
        self.record_viewer(execution, &serving).await
    }

    pub async fn running_viewer(&self, execution: &ExecutionId) -> Result<Option<Viewer>> {
        let viewer = self.recorded_viewer(execution).await?;
        Ok(viewer.filter(|viewer| runs(&viewer.process)))
    }

    async fn recorded_viewer(&self, execution: &ExecutionId) -> Result<Option<Viewer>> {
        Ok(recorded(&self.store.state(), execution))
    }

    async fn reuse_recorded_viewer(&self, demo: &Running) -> Result<Option<u16>> {
        let Some(viewer) = self.recorded_viewer(&demo.execution_id).await? else {
            return Ok(None);
        };
        if !runs(&viewer.process) {
            self.retire_viewer(demo, &viewer).await?;
            return Ok(None);
        }
        let port = viewer.port;
        if !viewer.serving {
            self.await_recorded_viewer(demo, viewer).await?;
        }
        Ok(Some(port))
    }

    /// Call this before the execution's records go. It fails, keeping them,
    /// while the viewer's process group is not proven stopped.
    pub async fn retire_execution_viewer(&self, execution: &ExecutionId) -> Result<()> {
        let Some(viewer) = self.recorded_viewer(execution).await? else {
            return Ok(());
        };
        (stop_recorded(&self.inventories, execution, &viewer.process).await)
            .context("its demo's viewer")
    }

    /// None while the viewer is not proven stopped, which keeps the
    /// execution's records until recovery forgets them once it is.
    pub async fn reported_end(
        &self,
        execution: &ExecutionId,
        exit_code: Option<i32>,
    ) -> Option<i32> {
        match self.retire_execution_viewer(execution).await {
            Ok(()) => exit_code,
            Err(error) => {
                log!("execution {execution} kept: {error:#}");
                None
            }
        }
    }

    async fn retire_viewer(&self, demo: &Running, viewer: &Viewer) -> Result<()> {
        let stopped = stop_recorded(&self.inventories, &demo.execution_id, &viewer.process);
        if let Err(error) = stopped.await {
            let message = format!("the earlier viewer of demo {}: {error:#}", demo.launch.name);
            return Err(Refusal::new(Reason::NotReady, message).into());
        }
        self.forget_viewer(&demo.execution_id).await;
        Ok(())
    }

    async fn viewer_place(&self, daemon: &dyn Daemon, demo: &Running) -> Result<Place> {
        let Joining {
            space,
            configured,
            ports,
        } = daemon.executions().joining(&demo.workspace_id).await?;
        let token = daemon.executions().scope_token(&demo.execution_id).await?;
        let execution = env::execution_environment(&space, &self.paths, &ports, &token);
        let paths = self.paths.clone();
        Ok(Place {
            space,
            paths,
            inherited: self.inherited.clone(),
            configured,
            execution,
        })
    }

    pub(crate) async fn record_viewer(
        &self,
        execution: &ExecutionId,
        viewer: &Viewer,
    ) -> Result<()> {
        let record = StoredViewer {
            execution_id: execution.clone(),
            serving: viewer.serving,
            port: viewer.port,
            process: viewer.process.clone(),
        };
        self.store
            .write(move |tx| {
                tx.put(&ViewerWriter::new(), record);
                Ok(())
            })
            .await
    }

    async fn forget_viewer(&self, execution: &ExecutionId) {
        let execution = Key::new(execution.as_str());
        let forgotten = (self.store).write(move |tx| {
            tx.remove(&ViewerWriter::new(), &execution);
            Ok(())
        });
        if let Err(error) = forgotten.await {
            log!("viewer record not forgotten: {error:#}");
        }
    }

    pub fn viewer_spawn_lock(&self, execution: &ExecutionId) -> Arc<AsyncMutex<()>> {
        self.viewers.spawn_lock(execution)
    }

    pub fn end_viewer(&self, execution: &ExecutionId) {
        self.viewers.end(execution);
    }
}

async fn reserve_viewer_port(daemon: &dyn Daemon, demo: &Running, caller: &Caller) -> Result<u16> {
    let name = &demo.launch.name;
    let request = PortRequest {
        port: None,
        env_var: None,
        reason: Some(format!("The viewer of demo {name}")),
        on_conflict: Some(ConflictPolicy::Auto),
    };
    let reserved = (daemon.ports())
        .reserve_port(&demo.workspace_id, name.clone(), request, caller)
        .await?;
    match reserved {
        Reserved::Port(port) => Ok(port),
        Reserved::Busy(message) => anyhow::bail!(message),
        Reserved::Approval(request) => {
            let message = format!(
                "the viewer of demo {name} waits for approval {} of its port; open the demo again once it is approved",
                request.number.approval()
            );
            Err(Refusal::new(Reason::NotReady, message).into())
        }
        Reserved::Unreserved => {
            anyhow::bail!("no port could be reserved for the viewer of demo {name}")
        }
    }
}

fn recorded(state: &State, execution: &ExecutionId) -> Option<Viewer> {
    let viewer = state.get::<ViewerKind>(&Key::new(execution.as_str()))?;
    Some(Viewer {
        port: viewer.port,
        process: viewer.process.clone(),
        serving: viewer.serving,
    })
}

/// A viewer serves only its demo, so nothing in its group has work to save.
async fn stop_recorded(
    inventories: &process::Inventories,
    execution: &ExecutionId,
    process: &Identity,
) -> Result<()> {
    // Its group ended with that boot; its number may name another now.
    if process.of_earlier_boot() {
        return Ok(());
    }
    if runs(process) {
        kill_group(process.pid);
    }
    let mut targets = group_members(inventories, execution, process.pid).await;
    targets.push(process.clone());
    targets.retain(runs);
    process::stop_verified(&targets).await?;
    group_ended(process.pid).await
}

async fn group_ended(group: u32) -> Result<()> {
    for _ in 0..GROUP_SETTLE_POLLS {
        if !process::group_alive(group).await.unwrap_or(true) {
            return Ok(());
        }
        tokio::time::sleep(START_POLL).await;
    }
    anyhow::bail!(
        "processes of its process group {group} still run; stop them, then open the demo again"
    )
}

async fn group_members(
    inventories: &process::Inventories,
    execution: &ExecutionId,
    group: u32,
) -> Vec<Identity> {
    match inventories.scan(HashSet::from([execution.clone()])).await {
        Ok(scan) => (scan.processes.into_iter())
            .map(|owned| owned.identity)
            .filter(|member| process::group_of(member) == Some(group))
            .collect(),
        Err(error) => {
            log!("viewer group {group} not scanned: {error:#}");
            Vec::new()
        }
    }
}

pub async fn connect(port: u16) -> Result<TcpStream> {
    match TcpStream::connect(("127.0.0.1", port)).await {
        Ok(connection) => Ok(connection),
        Err(v4) => TcpStream::connect(("::1", port))
            .await
            .map_err(|_| v4.into()),
    }
}

async fn takes_connection(port: u16) -> bool {
    matches!(
        tokio::time::timeout(PROBE_LIMIT, connect(port)).await,
        Ok(Ok(_))
    )
}

/// A new viewer's readiness check would take another listener for its own.
async fn refuse_occupied(port: u16, demo: &str) -> Result<()> {
    if !takes_connection(port).await {
        return Ok(());
    }
    let message = format!(
        "port {port}, reserved for the viewer of demo {demo}, is in use by another process; stop it, or `shoal release ports/{demo}` so the next open reserves another"
    );
    Err(Refusal::new(Reason::NotReady, message).into())
}

pub(crate) fn runs(process: &Identity) -> bool {
    process::alive(process).unwrap_or(false) && !process::unreaped(process).unwrap_or(true)
}

struct Place {
    space: ExecutionSpace,
    paths: Paths,
    inherited: shoal_core::env::Environment,
    configured: BTreeMap<String, OsString>,
    execution: BTreeMap<String, OsString>,
}

struct Starting {
    child: Child,
    process: Identity,
    program: String,
    log: PathBuf,
}

impl Starting {
    /// The viewer writes its errors to a file, which needs no reader, so it
    /// may write them after the daemon goes.
    fn spawn(demo: &Running, port: u16, place: &Place) -> Result<Self> {
        let command = (demo.launch)
            .filled_viewer_command(port)
            .context("the demo has no viewer")?;
        let (program, args) = command.split_first().context("the viewer has no program")?;
        let log = place.paths.viewer_log(&place.space.id, &demo.launch.name);
        let errors = create_log(&log)?;
        let mut viewer = Command::new(program);
        env::apply_space_identity(&mut viewer, &place.space, &place.paths, &place.inherited);
        env::apply_configured(&mut viewer, &place.configured);
        let child = viewer
            .args(args)
            .current_dir(&place.space.path)
            .envs(&place.execution)
            .envs(&demo.launch.environment)
            .env(env::EXECUTION_ID, &demo.execution_id)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(errors)
            .process_group(0)
            .spawn()
            .map_err(|error| not_started(program, error))?;
        let pid = child.id().context("the viewer exited at once")?;
        let process = match process::capture(pid) {
            Ok(Some(process)) => process,
            _ => {
                abandon(child);
                let message = format!("viewer {program} exited{}", printed(&log));
                return Err(Refusal::new(Reason::NotReady, message).into());
            }
        };
        Ok(Self {
            child,
            process,
            program: program.clone(),
            log,
        })
    }

    async fn serve(mut self, port: u16) -> Result<()> {
        match self.await_port(port).await {
            Ok(()) => {
                tokio::spawn(async move { self.child.wait().await });
                Ok(())
            }
            Err(error) => {
                self.stop().await;
                Err(error)
            }
        }
    }

    async fn await_port(&mut self, port: u16) -> Result<()> {
        let (child, process, log) = (&mut self.child, &self.process, &self.log);
        let exited = || {
            if !process::unreaped(process).unwrap_or(false) {
                return Ok(None);
            }
            // Until it is reaped, its ID still names the group it leads, so
            // what it started there goes with it.
            kill_group(process.pid);
            let status = child.try_wait()?;
            let status = status.map_or_else(
                || "exited".to_owned(),
                |status| format!("exited with {status}"),
            );
            Ok(Some(format!("{status}{}", printed(log))))
        };
        await_port(port, &self.program, exited).await
    }

    async fn stop(mut self) {
        stop_unreaped(&mut self.child).await;
    }
}

async fn await_port(
    port: u16,
    program: &str,
    mut exited: impl FnMut() -> Result<Option<String>>,
) -> Result<()> {
    let deadline = Instant::now() + START_LIMIT;
    loop {
        // Checked before the port: another process can listen there once
        // `refuse_occupied` passed, and its connection proves nothing of a
        // viewer that exited.
        if let Some(how) = exited()? {
            let message = format!("viewer {program} {how}");
            return Err(Refusal::new(Reason::NotReady, message).into());
        }
        if takes_connection(port).await {
            return Ok(());
        }
        if Instant::now() >= deadline {
            let message = format!(
                "viewer {program} took no connection on port {port} within {}s",
                START_LIMIT.as_secs()
            );
            return Err(Refusal::new(Reason::NotReady, message).into());
        }
        tokio::time::sleep(START_POLL).await;
    }
}

fn abandon(mut child: Child) {
    tokio::spawn(async move { stop_unreaped(&mut child).await });
}

async fn stop_unreaped(child: &mut Child) {
    if let Some(pid) = child.id() {
        kill_group(pid);
    }
    let _ = child.wait().await;
}

fn kill_group(leader: u32) {
    if let Some(leader) = i32::try_from(leader).ok().and_then(Pid::from_raw) {
        let _ = kill_process_group(leader, Signal::KILL);
    }
}

fn create_log(log: &Path) -> Result<std::fs::File> {
    if let Some(directory) = log.parent() {
        std::fs::create_dir_all(directory)?;
    }
    std::fs::File::create(log).with_context(|| format!("create {}", log.display()))
}

fn printed(log: &Path) -> String {
    let errors = tail(log).unwrap_or_default();
    let lines: Vec<_> = errors.lines().collect();
    let last = &lines[lines.len().saturating_sub(ERROR_LINES)..];
    if last.is_empty() {
        return String::new();
    }
    format!(": {}", last.join("\n"))
}

fn tail(log: &Path) -> Result<String> {
    use std::io::{Read as _, Seek as _, SeekFrom};
    let mut file = std::fs::File::open(log)?;
    let length = file.metadata()?.len();
    file.seek(SeekFrom::Start(length.saturating_sub(ERROR_BYTES)))?;
    let mut bytes = Vec::new();
    file.take(ERROR_BYTES).read_to_end(&mut bytes)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn not_started(program: &str, error: std::io::Error) -> anyhow::Error {
    let message = match error.kind() {
        std::io::ErrorKind::NotFound if program == SERVE_SIM.0 => format!(
            "{program} is not installed; install it with `{}`",
            SERVE_SIM.1
        ),
        std::io::ErrorKind::NotFound => format!("viewer {program} is not installed"),
        _ => format!("viewer {program} did not start: {error}"),
    };
    Refusal::new(Reason::NotReady, message).into()
}

#[cfg(test)]
mod tests;
