//! Spawning a tracked command in its workspace, with the environment, agent
//! Git profile and output streams its mode gives it.
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use std::{
    collections::BTreeMap,
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
    process::Stdio,
};

use anyhow::{Context, Result};
use tokio::process::{Child, Command};

mod account;

use super::Mode;
use crate::{
    client::connection::CommandPaths,
    env::{self, Environment},
    model::ExecutionPlan,
    paths::Paths,
};
use shoal_core::build_tools;
use shoal_core::execution::Terminal;
use shoal_core::python::SEARCH_PATH;
use shoal_protocol::transcripts::AgentEnvironment;
use shoal_protocol::{
    config::value::{Value, ValueKey},
    space_names::SpaceSelector,
};

/// What an agent's or publishing child receives beyond the workspace
/// environment: the agent Git profile and, for agents, the configured secrets
/// and the output default.
pub(super) struct AgentLaunch {
    pub(super) git: super::agent_git::Launch,
    /// The helper that holds back an agent's pushes where its `push`
    /// permission asks.
    pub(super) push_gate: super::agent_git::push_gate::Launch,
    pub(super) secrets: shoal_core::secrets::Launch,
    pub(super) output: Option<(&'static str, &'static str)>,
    /// The state directory whose Python package the agent imports.
    pub(super) python: Option<PathBuf>,
    /// The agent's integration, which launch profiles share with their base.
    pub(super) integration: Option<crate::ai::IntegrationKind>,
    /// What the agent's `[agents.profiles.<name>]` entry changes in its environment, last.
    pub(super) environment: crate::ai::Environment,
    pub(super) home: PathBuf,
    /// The environment the wrapper inherited, which the agent's own extends.
    pub(super) inherited: Environment,
    /// The proxy the agent's API requests go through, which
    /// [`AgentLaunch::start_proxy`] runs as long as this wrapper does.
    pub(super) routed: Option<shoal_core::proxy::Proxy>,
    /// The key `routed` names by command, with the value the command
    /// printed, fetched before the execution registers: the daemon cannot
    /// stop a launch until its agent starts.
    pub(super) fetched_key: Option<(Value, String)>,
    /// The daemon and the space it reads a key another machine prints
    /// for; none where no launch registers one.
    pub(super) daemon: Option<KeyDaemon>,
    pub(super) proxy: Option<crate::proxy::Running>,
    /// Whether the agent reads keys from the wrapper's terminal, which the
    /// wrapper reports.
    pub(super) reads_terminal: bool,
}

/// The daemon a launch asks for a key another machine prints, and the
/// space it asks for.
#[derive(Clone)]
pub(super) struct KeyDaemon {
    pub(super) paths: CommandPaths,
    pub(super) space: SpaceSelector,
}

/// How long a proxy's key command may run once the launch has registered.
const KEY_COMMAND_LIMIT: std::time::Duration = std::time::Duration::from_secs(60);

/// Run the command that `routed` takes its key from, when it names one,
/// asking `daemon` for one another machine runs.
pub(super) async fn fetch_command_key(
    routed: Option<&shoal_core::proxy::Proxy>,
    daemon: Option<&KeyDaemon>,
) -> Result<Option<(Value, String)>> {
    let Some(key) = routed
        .and_then(|proxy| proxy.key.as_ref())
        .filter(|key| key.runs_command())
    else {
        return Ok(None);
    };
    let value = read_key(key, daemon, |_| None).await;
    Ok(Some((key.clone(), value.context("the proxy's key")?)))
}

/// The proxy's key `key`: one another machine prints from `daemon`, and
/// any other read here, from `variable` for one it names.
async fn read_key(
    key: &Value,
    daemon: Option<&KeyDaemon>,
    variable: impl Fn(&str) -> Option<OsString>,
) -> Result<String> {
    match key.on() {
        Some(_) => daemon_key(key, daemon).await,
        None => shoal_core::value::resolve(key, variable).await,
    }
}

/// The key `key` another machine prints, which `daemon` asks that machine
/// for by the command its own config gives a proxy.
async fn daemon_key(key: &Value, daemon: Option<&KeyDaemon>) -> Result<String> {
    let daemon = daemon.context("this launch has no daemon to ask")?;
    let key = ValueKey::ProxyKey { key: key.clone() };
    crate::client::config::config_value(&daemon.paths, daemon.space.clone(), key).await
}

impl AgentLaunch {
    /// Hold back the agent's pushes through `gate` in place of the one it
    /// launched with.
    pub(super) fn regate(&mut self, gate: super::agent_git::push_gate::Launch) {
        self.push_gate = gate;
    }

    /// Start the agent's proxy for its launch as `command` in `directory`,
    /// with the workspace's `environment`, which its key may come from.
    pub(super) async fn start_proxy(
        &mut self,
        command: &[OsString],
        directory: &Path,
        environment: &BTreeMap<String, OsString>,
    ) -> Result<()> {
        let Some(routed) = &self.routed else {
            return Ok(());
        };
        let upstream = self.upstream(routed, command, directory, environment)?;
        self.run_proxy(&upstream, environment).await
    }

    /// Run the agent's proxy, forwarding to `upstream`.
    async fn run_proxy(
        &mut self,
        upstream: &str,
        environment: &BTreeMap<String, OsString>,
    ) -> Result<()> {
        let key = match self.routed.as_ref().and_then(|routed| routed.key.as_ref()) {
            Some(key) => Some(self.proxy_key(key, environment).await?),
            None => None,
        };
        self.proxy = Some(crate::proxy::start(upstream, key.as_deref()).await?);
        Ok(())
    }

    /// Where `proxy` forwards the requests of the agent launched as
    /// `command` in `directory` with the workspace's `environment`, as the
    /// agent sees it.
    fn upstream(
        &self,
        proxy: &shoal_core::proxy::Proxy,
        command: &[OsString],
        directory: &Path,
        environment: &BTreeMap<String, OsString>,
    ) -> Result<String> {
        let configured = self.configured_environment(environment);
        let variable = |name: &str| self.variable(&configured, name);
        crate::agents::upstream(
            self.kind(),
            proxy,
            command,
            directory,
            &variable,
            &self.home,
        )
    }

    /// The value of the proxy's `key`: the one fetched before the launch
    /// registered for the same command, otherwise read now. Only a restore
    /// whose proxy changed runs a key command now, while the daemon awaits
    /// the agent's start without taking stops, so the command gets
    /// [`KEY_COMMAND_LIMIT`].
    async fn proxy_key(
        &self,
        key: &Value,
        environment: &std::collections::BTreeMap<String, OsString>,
    ) -> Result<String> {
        if let Some((fetched, value)) = &self.fetched_key
            && fetched == key
        {
            return Ok(value.clone());
        }
        let configured = self.configured_environment(environment);
        let variable = |name: &str| self.variable(&configured, name);
        let resolved = read_key(key, self.daemon.as_ref(), variable);
        tokio::time::timeout(KEY_COMMAND_LIMIT, resolved)
            .await
            .map_err(|_| {
                anyhow::anyhow!(
                    "its command did not finish within {}s",
                    KEY_COMMAND_LIMIT.as_secs()
                )
            })
            .flatten()
            .context("the proxy's key")
    }

    /// Run the restored agent, launched as `command` in `directory` with the
    /// workspace's `environment`, through `proxy`, which its restore command
    /// was resolved with: the one running when it is the same and forwards
    /// where this launch's requests go, otherwise a new one, or none. Whether
    /// it changed, so what the old one reported no longer holds.
    pub(super) async fn restart_proxy(
        &mut self,
        proxy: Option<shoal_core::proxy::Proxy>,
        command: &[OsString],
        directory: &Path,
        environment: &BTreeMap<String, OsString>,
    ) -> Result<bool> {
        let upstream = match &proxy {
            Some(proxy) => Some(self.upstream(proxy, command, directory, environment)?),
            None => None,
        };
        let running = self.proxy.as_ref().map(|running| running.upstream.as_str());
        if self.routed == proxy && running == upstream.as_deref() {
            return Ok(false);
        }
        self.routed = proxy;
        self.proxy = None;
        if let Some(upstream) = upstream {
            self.run_proxy(&upstream, environment).await?;
        }
        Ok(true)
    }

    /// Have the agent's proxy, when one runs, report to the daemon for
    /// `execution` in `workspace`, its turns' ends when the proxy's failure
    /// stream ends them.
    pub(super) fn report_proxy(
        &mut self,
        paths: &CommandPaths,
        workspace: &SpaceId,
        execution: &ExecutionId,
    ) {
        let ends_turns = crate::agents::proxy_ends_turns(self.kind());
        if let Some(proxy) = self.proxy.as_mut() {
            proxy.report_turns(paths, workspace, execution, ends_turns);
        }
    }

    /// The integration the agent runs with.
    fn kind(&self) -> crate::ai::IntegrationKind {
        self.integration.unwrap_or(crate::ai::IntegrationKind::None)
    }

    /// What the agent's launch adds to this process's environment: the
    /// workspace's `environment`, the secrets, then the agent's own. Its
    /// proxy reads its key, routing and headers from this, as the agent does.
    fn configured_environment(
        &self,
        environment: &BTreeMap<String, OsString>,
    ) -> BTreeMap<String, OsString> {
        let mut configured = environment.clone();
        configured.extend(self.secrets.environment());
        self.environment.layer(&mut configured, &self.home);
        configured
    }

    /// Variable `name` as the agent sees it: as `configured` sets it, else
    /// as this process has it unless the agent's own environment removes it.
    fn variable(&self, configured: &BTreeMap<String, OsString>, name: &str) -> Option<OsString> {
        if self.environment.remove.contains(name) && !configured.contains_key(name) {
            return None;
        }
        crate::env::configured_var(configured, name, &self.inherited)
    }

    /// `command` with its proxy placeholders filled in, for an agent that
    /// runs with the workspace's `environment` and its own.
    fn route(
        &self,
        command: &[OsString],
        environment: &BTreeMap<String, OsString>,
        directory: &std::path::Path,
    ) -> Result<Vec<OsString>> {
        let (Some(proxy), Some(routed)) = (&self.proxy, &self.routed) else {
            return Ok(command.to_vec());
        };
        let configured = self.configured_environment(environment);
        let url = crate::agents::agent_url(self.kind(), &proxy.url, routed);
        let routing = crate::agents::Routing {
            url: &url,
            directory,
            private: proxy.private_dir(),
            replaces_credentials: routed.key.is_some(),
        };
        let environment = AgentEnvironment {
            removed: &self.environment.remove,
            ..AgentEnvironment::new(&self.home, &configured, &self.inherited)
        };
        crate::agents::route_through_proxy(self.kind(), command.to_vec(), &routing, &environment)
    }

    /// Give `command` the agent's environment, over the workspace's
    /// `environment`, and, when its proxy runs, the defaults that go with it
    /// and the key the proxy wants. Its own `env_remove` still removes those
    /// defaults. The push gate comes after it, so that no configured
    /// variable removes the gate, and the gate includes the system config
    /// file the rest names.
    fn apply(&self, command: &mut Command, environment: &BTreeMap<String, OsString>) -> Result<()> {
        self.git.apply(command.as_std_mut(), &self.inherited);
        self.secrets.apply(command, &self.inherited);
        self.apply_defaults(command, environment);
        self.environment.apply(command.as_std_mut(), &self.home);
        self.apply_python(command);
        self.apply_proxy_key(command, environment);
        self.push_gate.apply(command, &self.inherited)
    }

    /// Give `command` what the agent's environment may replace: the output
    /// default and, when its proxy runs, the defaults that go with it.
    fn apply_defaults(&self, command: &mut Command, environment: &BTreeMap<String, OsString>) {
        command.envs(self.output);
        if self.proxy.is_some() {
            command.envs(self.proxy_defaults(environment));
        }
    }

    /// Put Shoal's Python package last on the agent's search path, after
    /// the one that the workspace's or the agent's environment set on
    /// `command`, else the one the wrapper inherited, so that no configured
    /// search path drops it.
    fn apply_python(&self, command: &mut Command) {
        let Some(state) = &self.python else {
            return;
        };
        let configured = (command.as_std().get_envs())
            .find(|(name, _)| *name == SEARCH_PATH)
            .map(|(_, value)| value.map(OsStr::to_owned));
        let current = match configured {
            Some(set_or_removed) => set_or_removed,
            None => self.inherited.var_os(SEARCH_PATH).map(OsStr::to_owned),
        };
        let search_path = shoal_core::python::search_path(current.as_deref(), state);
        command.env(SEARCH_PATH, search_path);
    }

    /// Give `command` the key its running proxy wants.
    fn apply_proxy_key(&self, command: &mut Command, environment: &BTreeMap<String, OsString>) {
        if let Some(proxy) = &self.proxy {
            command.envs(self.proxy_environment(&proxy.key, environment));
        }
    }

    /// The variables the agent gets through its proxy that its environment
    /// leaves unset.
    fn proxy_defaults(
        &self,
        environment: &BTreeMap<String, OsString>,
    ) -> Vec<(&'static str, &'static str)> {
        let configured = self.configured_environment(environment);
        let variable = |name: &str| crate::env::configured_var(&configured, name, &self.inherited);
        crate::agents::proxy_defaults(self.kind(), &variable)
    }

    /// What the agent's environment gets so its requests name its proxy's
    /// `key`, joining what it has, such as its own extra headers.
    fn proxy_environment(
        &self,
        key: &str,
        environment: &BTreeMap<String, OsString>,
    ) -> Vec<(&'static str, OsString)> {
        let configured = self.configured_environment(environment);
        let variable = |name: &str| self.variable(&configured, name);
        crate::agents::proxy_environment(self.kind(), key, &variable)
    }
}

/// Spawn `command` in a process group of its own, which takes `terminal`
/// as it starts, through `launcher`, which runs it in a scope of its own
/// where it names one.
pub(super) fn spawn(
    (paths, env): (&Paths, &Environment),
    plan: &ExecutionPlan,
    command: &[OsString],
    mode: &Mode,
    auth: Option<&AgentLaunch>,
    terminal: Option<&Terminal>,
    launcher: &[OsString],
) -> Result<Child> {
    let command = match auth {
        Some(auth) => auth.route(command, &plan.environment, &plan.space.path)?,
        None => command.to_vec(),
    };
    let (program, args) = command.split_first().context("no command to run")?;
    let concurrency = concurrency_of(mode, &command);
    let mut process = Command::new(program);
    process
        .args(args)
        .args(&concurrency.arguments)
        .current_dir(mode.directory(&plan.space.path));
    configure_environment(&mut process, (paths, env), plan);
    if let Some(auth) = auth {
        auth.apply(&mut process, &plan.environment)?;
    }
    // Shoal authorized these pushes itself, so an enclosing agent's push
    // rewrites would only ask again.
    if matches!(mode, Mode::Publish | Mode::Merge { .. }) {
        crate::git::push_gate::strip(&mut process, env);
    }
    // A merge pushes the default branch as the user, not as an enclosing
    // agent's account.
    if matches!(mode, Mode::Merge { .. }) {
        super::agent_git::git_credential::strip(&mut process, env);
    }
    export_execution(&mut process, paths, plan);
    if mode.counts_inner_runs() {
        process.env(env::ADMITTED_RUN, "1");
    }
    let inherited = |name: &str| env::configured_var(&plan.environment, name, env);
    if let Some(jobs) = mode.admission().and_then(|admission| admission.jobs()) {
        process.envs(jobs.environment(program.as_ref(), inherited));
    }
    // A variable the command already has is the agent's own choice.
    for (name, value) in concurrency.environment {
        if inherited(name).is_none() {
            process.env(name, value);
        }
    }
    // A demo is the user's, so the agent's output setting stays behind, and
    // its own port or device wins over a reservation exported as `PORT`.
    if let Mode::Demo { launch } = mode {
        process.env_remove(env::OUTPUT).envs(&launch.environment);
    }
    let (stdin, stdout, stderr) = match mode {
        Mode::Detached { log, acp, .. } => {
            let file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(log)
                .with_context(|| format!("open {}", log.display()))?;
            match acp {
                // The agent talks to the wrapper, its client, on its standard
                // streams.
                Some(_) => (Stdio::piped(), Stdio::piped(), Stdio::from(file)),
                None => {
                    let copy = file.try_clone()?;
                    (Stdio::null(), Stdio::from(file), Stdio::from(copy))
                }
            }
        }
        Mode::Publish => (
            Stdio::inherit(),
            Stdio::from(std::io::stderr()),
            Stdio::inherit(),
        ),
        _ => (Stdio::inherit(), Stdio::inherit(), Stdio::inherit()),
    };
    let space = Some(&plan.space.id);
    let mut process = shoal_core::service::work::launch::launched(process, launcher, space);
    restore_terminal_stops(&mut process);
    // After the launcher's command replaced the original, whose own setup
    // it does not copy.
    if let Some(jobs) = mode.admission().and_then(|admission| admission.jobs()) {
        jobs.pass_to(&mut process);
    }
    shoal_core::process::oom::start_at_last(&mut process);
    shoal_core::process::tier::start_at(&mut process, plan.tier);
    if let Some(terminal) = terminal {
        terminal.hand_over_at_start(&mut process);
    }
    process
        .stdin(stdin)
        .stdout(stdout)
        .stderr(stderr)
        .process_group(0)
        .kill_on_drop(true)
        .spawn()
        .context("launch workspace command")
}

/// What makes the build tools of an admitted `command` in `mode` run the
/// jobs the daemon granted it as it started.
fn concurrency_of(mode: &Mode, command: &[OsString]) -> build_tools::Applied {
    let Some(admission) = mode.admission() else {
        return build_tools::Applied::default();
    };
    let applied = (admission.jobs_at_start())
        .map(|jobs| build_tools::apply(admission.tools(), jobs, command));
    applied.unwrap_or_default()
}

/// Let the command stop when it uses the terminal from the background, as a
/// shell's job does. This holds even where this wrapper started with those
/// stops ignored, as in a pane tmux's `respawn-pane` started. A command
/// whose standard input is another file gets the terminal only after it
/// starts. Its use of the terminal before then waits for the handover
/// instead of failing with EIO.
fn restore_terminal_stops(process: &mut Command) {
    // SAFETY: sigaction is async-signal-safe, and the closure runs in the
    // forked child before exec without allocating.
    unsafe {
        process.pre_exec(|| {
            let mut default: libc::sigaction = std::mem::zeroed();
            default.sa_sigaction = libc::SIG_DFL;
            for signal in [libc::SIGTTIN, libc::SIGTTOU] {
                if libc::sigaction(signal, &default, std::ptr::null_mut()) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
            }
            Ok(())
        });
    }
}

/// Export the space's identity and the environment it gives the execution,
/// dropping stale port variables inherited, in `inherited`, from an
/// enclosing execution.
fn configure_environment(
    process: &mut Command,
    (paths, inherited): (&Paths, &Environment),
    plan: &ExecutionPlan,
) {
    env::apply_space_identity(process, &plan.space, paths, inherited);
    env::apply_configured(process, &plan.environment);
}

/// Export the execution's scope and port reservations last, so no configured
/// variable replaces or removes them.
fn export_execution(process: &mut Command, paths: &Paths, plan: &ExecutionPlan) {
    process
        .envs(env::execution_environment(
            &plan.space,
            paths,
            &plan.ports,
            &plan.scope_token,
        ))
        .env(env::EXECUTION_ID, &plan.id);
}

#[cfg(test)]
mod tests;
