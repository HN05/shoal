//! Herdr as a terminal host: a tab per place beside the caller's pane. See
//! `docs/design/terminals.md`.
use std::{
    collections::BTreeMap,
    ffi::OsString,
    path::{Path, PathBuf},
};

use anyhow::{Context as _, Result, bail};
use serde::{Deserialize, de::DeserializeOwned};
use tokio::process::Command;

use futures_util::future::BoxFuture;

use super::{
    Demo, Host, Options, PlaceState, Session, Start, Watched,
    host::{Closes, Demos, Places, Sessions, Types, Watches},
    typed,
};

mod attach;
mod demo;
mod tabs;
mod workspaces;
use crate::{
    config,
    env::Environment,
    process::tty,
    sessions::{HostName, Origin, herdr},
    state::AgentState,
    subprocess::Run,
};

/// Herdr opens tabs beside the caller's pane and reads agent state from the
/// pane's process, so agents in its panes run in place. As the default host,
/// it opens tabs for a terminal no host serves in a workspace of its own.
pub(super) struct Herdr;

impl Host for Herdr {
    fn name(&self) -> HostName {
        HostName::Herdr
    }

    fn serves(&self, env: &Environment) -> bool {
        in_herdr(env)
    }

    /// The `herdr` the variables of `env` name, otherwise one on PATH.
    fn ensure_installed(&self, env: &Environment) -> Result<()> {
        ensure_reachable(&workspaces::server_here(env))
    }

    fn places(&self) -> Option<&dyn Places> {
        Some(self)
    }

    fn watches(&self) -> Option<&dyn Watches> {
        Some(self)
    }

    fn closes(&self) -> Option<&dyn Closes> {
        Some(self)
    }

    fn sessions(&self) -> Option<&dyn Sessions> {
        Some(self)
    }

    fn demos(&self) -> Option<&dyn Demos> {
        Some(self)
    }

    fn types(&self) -> Option<&dyn Types> {
        Some(self)
    }
}

impl Places for Herdr {
    fn group<'a>(
        &'a self,
        near: Option<&'a Origin>,
        label: &'a str,
        cwd: &'a Path,
        env: &'a Environment,
    ) -> BoxFuture<'a, Result<Option<Origin>>> {
        Box::pin(async move {
            workspaces::labelled(near, (label, cwd), env)
                .await
                .map(Some)
        })
    }

    /// A tab, whose pane is the place.
    fn open<'a>(&'a self, start: &'a Start<'a>) -> BoxFuture<'a, Result<Origin>> {
        Box::pin(open_tab(start))
    }

    /// A pane back at its shell prompt, as it is after the wrapper exits.
    fn run_in_place<'a>(
        &'a self,
        _state: &'a Path,
        place: &'a Origin,
        argv: &'a [OsString],
        env: &'a [(&'a str, String)],
        _inherited: &'a Environment,
    ) -> BoxFuture<'a, Result<bool>> {
        Box::pin(run_at_prompt(place, argv, env))
    }

    /// Its tab, focused; from a terminal outside Herdr, shown in a Herdr
    /// client attached to the tab's session.
    fn show<'a>(
        &'a self,
        place: &'a Origin,
        _name: &'a str,
        env: &'a Environment,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(attach::reveal(place, env))
    }

    fn background_places(&self) -> &'static str {
        "Herdr tabs"
    }

    fn background_place(&self, _name: &str) -> String {
        "in a background Herdr tab".into()
    }

    fn origin(&self, env: &Environment) -> Option<Origin> {
        origin(env)
    }

    fn place_variables(&self) -> &'static [&'static str] {
        &["HERDR_ENV", "HERDR_PANE_ID", "HERDR_TAB_ID"]
    }

    fn server_variables(&self) -> &'static [&'static str] {
        herdr::SERVER_SELECTION
    }

    fn names_places(&self) -> bool {
        true
    }

    /// The tab holding the pane.
    fn rename_place<'a>(
        &'a self,
        place: &'a Origin,
        expected: Option<&'a str>,
        label: &'a str,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(tabs::rename(place, expected, label))
    }
}

impl Watches for Herdr {
    fn place_state<'a>(
        &'a self,
        place: &'a Watched,
        env: &'a Environment,
    ) -> BoxFuture<'a, Result<PlaceState>> {
        Box::pin(tabs::state(&place.id, env))
    }

    /// Closing a pane's tab ends every pane in it.
    fn closing_ends<'a>(
        &'a self,
        place: &'a str,
        here: &'a str,
        env: &'a Environment,
    ) -> BoxFuture<'a, bool> {
        Box::pin(tabs::shared(place, here, env))
    }
}

impl Closes for Herdr {
    /// The tab holding the pane.
    fn close_place<'a>(
        &'a self,
        place: &'a str,
        env: &'a Environment,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(tabs::close(place, env))
    }
}

/// Herdr keeps no sessions of its own: an agent or chat in one of its panes
/// is reached through its tab.
impl Sessions for Herdr {
    /// The pane, under its tab's label, while it is open.
    fn session_at<'a>(&'a self, place: &'a Origin) -> BoxFuture<'a, Result<Option<Session>>> {
        Box::pin(attach::session_at(place))
    }
}

impl Demos for Herdr {
    fn start_demo<'a>(&'a self, demo: &'a Demo<'a>) -> BoxFuture<'a, Result<Origin>> {
        Box::pin(demo::start(demo))
    }

    fn demo_screen<'a>(&'a self, place: &'a Origin) -> BoxFuture<'a, Result<String>> {
        Box::pin(demo::screen(place))
    }
}

impl Types for Herdr {
    fn send_keys<'a>(&'a self, place: &'a Origin, keys: &'a str) -> BoxFuture<'a, Result<()>> {
        Box::pin(demo::send(place, keys))
    }
}

/// Refuse when neither the `herdr` the variables `data` record nor one on
/// PATH exists, as [`herdr::command`] runs one of them.
fn ensure_reachable(data: &BTreeMap<String, String>) -> Result<()> {
    if herdr::named_program(data).is_some() {
        return Ok(());
    }
    crate::tools::ensure_program("background launch", "herdr")
}

pub(super) fn options(config: &config::Herdr) -> Options {
    Options {
        enabled: config.enabled,
        opens_places: config.new_tab,
        opens_splits: false,
        name_template: config.tab_name.clone(),
        group_template: Some(config.workspace_name.clone()),
        close_when_done: config.close_when_done,
        nested_zmx: config.nested_zmx,
    }
}

/// The pane the process that inherited `env` runs in, in its Herdr
/// workspace, with the variables that reach Herdr's server, so a later
/// start opens its tab in the same workspace.
fn origin(env: &Environment) -> Option<Origin> {
    in_herdr(env).then(|| Origin {
        host: HostName::Herdr,
        group: env.nonempty(WORKSPACE_VAR).map(ToOwned::to_owned),
        place: current_pane(env),
        data: (env.iter())
            .filter_map(|(name, value)| Some((name.to_str()?, value.to_str()?)))
            .filter(|(name, _)| {
                name.starts_with("HERDR_")
                    && !matches!(*name, "HERDR_PANE_ID" | "HERDR_TAB_ID" | WORKSPACE_VAR)
            })
            .map(|(name, value)| (name.to_owned(), value.to_owned()))
            .collect(),
        owned: false,
        instance: None,
        nested: None,
    })
}

const WORKSPACE_VAR: &str = "HERDR_WORKSPACE_ID";

fn herdr(origin: &Origin) -> Command {
    herdr::command(&origin.data)
}

/// Whether the process that inherited `env` runs in Herdr, so new tabs can
/// open beside it.
fn in_herdr(env: &Environment) -> bool {
    env.var("HERDR_ENV") == Some("1")
}

/// Run `argv` in `pane` once it is back at its shell prompt. The pane's shell
/// keeps its own environment, so `env` goes along on the command.
async fn run_at_prompt(pane: &Origin, argv: &[OsString], env: &[(&str, String)]) -> Result<bool> {
    let Some(id) = pane.place.as_deref() else {
        return Ok(false);
    };
    if !at_prompt(pane, id).await {
        return Ok(false);
    }
    let mut command = vec!["env".into()];
    command.extend(
        env.iter()
            .map(|(name, value)| format!("{name}={value}").into()),
    );
    command.extend_from_slice(argv);
    run_in_pane(pane, id, &command).await?;
    Ok(true)
}

/// A pane that is gone, unreadable or running a program is not at its prompt.
async fn at_prompt(origin: &Origin, pane: &str) -> bool {
    processes(origin, pane)
        .await
        .is_some_and(|processes| processes.shell_in_foreground())
}

/// Wait until the shell of `pane`, a new pane, is at its prompt, reading its
/// terminal on this machine, where its Herdr server runs.
async fn await_prompt(origin: &Origin, pane: &str) {
    let terminal = shell_terminal(origin, pane).await;
    typed::await_prompt(|| std::future::ready(terminal.as_deref().and_then(tty::canonical))).await;
}

/// The terminal of `pane`'s shell, when Herdr names the shell's process.
async fn shell_terminal(origin: &Origin, pane: &str) -> Option<PathBuf> {
    let shell = processes(origin, pane).await?.shell_pid?;
    tty::of(u32::try_from(shell).ok()?)
}

/// The processes of `pane`, `None` when it is gone or unreadable.
async fn processes(origin: &Origin, pane: &str) -> Option<PaneProcesses> {
    let mut info = herdr(origin);
    info.args(["pane", "process-info", "--pane"]).arg(pane);
    let output = Run::new(info).checked().await.ok()?;
    serde_json::from_slice::<ProcessInfo>(&output.stdout)
        .ok()
        .map(|info| info.result.process_info)
}

fn current_pane(env: &Environment) -> Option<String> {
    if !in_herdr(env) {
        return None;
    }
    env.nonempty("HERDR_PANE_ID").map(ToOwned::to_owned)
}

/// Run `start` in a new tab once its shell is at its prompt, returning its
/// pane.
async fn open_tab(start: &Start<'_>) -> Result<Origin> {
    let origin = start
        .origin
        .context("Shoal has no Herdr workspace to open a tab in")?;
    let created = created(tab_command(
        origin,
        start.cwd,
        start.label,
        start.focus,
        start.env,
    )?)
    .await?;
    let place = Origin {
        place: Some(created.root_pane.pane_id),
        owned: true,
        ..origin.clone()
    };
    await_prompt(origin, place.id()).await;
    run_in_pane(origin, place.id(), start.argv).await?;
    Ok(place)
}

/// The command that creates a tab at `cwd` with `env` in the Herdr
/// workspace of `origin`. Herdr starts it in its server's environment, so
/// `env` carries what the tab needs from the caller's.
fn tab_command(
    origin: &Origin,
    cwd: &Path,
    label: &str,
    focus: bool,
    env: &[(&str, String)],
) -> Result<Command> {
    let workspace = origin
        .group
        .as_deref()
        .context("Herdr did not provide HERDR_WORKSPACE_ID")?;
    let mut create = herdr(origin);
    create
        .args(["tab", "create", "--workspace"])
        .arg(workspace)
        .arg("--cwd")
        .arg(cwd)
        .arg("--label")
        .arg(label)
        .arg(if focus { "--focus" } else { "--no-focus" });
    for (name, value) in env {
        create.arg("--env").arg(format!("{name}={value}"));
    }
    Ok(create)
}

async fn created(create: Command) -> Result<CreatedResult> {
    let output = Run::new(create).checked().await?;
    let created: Created =
        serde_json::from_slice(&output.stdout).context("invalid Herdr tab creation response")?;
    Ok(created.result)
}

async fn run_in_pane(origin: &Origin, pane: &str, argv: &[OsString]) -> Result<()> {
    let mut run = herdr(origin);
    run.args(["pane", "run"])
        .arg(pane)
        .arg(shell_command(argv)?);
    Run::new(run)
        .checked()
        .await
        .context("run Shoal in the Herdr tab (tab retained)")?;
    Ok(())
}

#[derive(Deserialize)]
struct ProcessInfo {
    result: ProcessInfoResult,
}
#[derive(Deserialize)]
struct ProcessInfoResult {
    process_info: PaneProcesses,
}
#[derive(Deserialize)]
struct PaneProcesses {
    foreground_process_group_id: Option<i64>,
    shell_pid: Option<i64>,
}

impl PaneProcesses {
    fn shell_in_foreground(&self) -> bool {
        self.shell_pid.is_some() && self.shell_pid == self.foreground_process_group_id
    }
}

#[derive(Deserialize)]
struct Created {
    result: CreatedResult,
}
#[derive(Deserialize)]
struct CreatedResult {
    root_pane: CreatedPane,
}
#[derive(Deserialize)]
struct CreatedPane {
    pane_id: String,
}

// Herdr's pane API sends shell text.
fn shell_command(argv: &[OsString]) -> Result<String> {
    let words = argv
        .iter()
        .map(|arg| arg.to_str().context("Herdr command path is not UTF-8"))
        .collect::<Result<Vec<_>>>()?;
    Ok(crate::shell::quote(&words))
}

/// Herdr's answer to `herdr <kind> get <id>` through `herdr`, or `None`
/// when it reports no such `kind`.
async fn query<T: DeserializeOwned>(mut herdr: Command, kind: &str, id: &str) -> Result<Option<T>> {
    herdr.args([kind, "get", id]);
    let output = Run::new(herdr)
        .capture()
        .await
        .with_context(|| format!("query Herdr {kind}"))?;
    if output.status.success() {
        return serde_json::from_slice(&output.stdout)
            .map(Some)
            .with_context(|| format!("invalid Herdr {kind} response"));
    }
    if herdr::not_found(&output, &format!("{kind}_not_found")) {
        return Ok(None);
    }
    bail!(
        "herdr {kind} get {id} failed: {}",
        crate::subprocess::diagnostic(&output.stderr).trim()
    )
}

/// The pane `id` on the server `herdr` reaches, or `None` when Herdr
/// reports it gone.
async fn pane(herdr: Command, id: &str) -> Result<Option<Pane>> {
    Ok(query::<PaneInfo>(herdr, "pane", id)
        .await?
        .map(|info| info.result.pane))
}

#[derive(Deserialize)]
struct PaneInfo {
    result: PaneResult,
}
#[derive(Deserialize)]
struct PaneResult {
    pane: Pane,
}
#[derive(Deserialize)]
struct Pane {
    tab_id: String,
    #[serde(default)]
    agent_status: AgentStatus,
}

#[derive(Deserialize)]
struct TabInfo {
    result: TabInfoResult,
}
#[derive(Deserialize)]
struct TabInfoResult {
    tab: TabState,
}
#[derive(Deserialize)]
struct TabState {
    #[serde(default)]
    agent_status: AgentStatus,
    label: Option<String>,
    /// Whether the tab is the one Herdr shows.
    #[serde(default)]
    focused: bool,
}

/// Herdr's view of an agent; `Done` is a finished turn not yet seen.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
enum AgentStatus {
    Idle,
    Working,
    Blocked,
    Done,
    #[default]
    #[serde(other)]
    Unknown,
}

impl AgentStatus {
    /// The turn state Shoal reads from Herdr's view.
    fn turn(self) -> Option<AgentState> {
        match self {
            Self::Idle | Self::Done => Some(AgentState::Idle),
            Self::Working => Some(AgentState::Working),
            Self::Blocked => Some(AgentState::Waiting),
            Self::Unknown => None,
        }
    }
}

#[cfg(test)]
mod tests;
