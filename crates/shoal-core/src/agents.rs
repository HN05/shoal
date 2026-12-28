pub mod acp;
mod args;
mod checks;
mod claude;
mod codex;
pub mod detached;
pub(crate) mod happy;
mod homes;
pub mod hook_reports;
pub mod hooks;
mod installed;
mod proxy;
pub mod refused_calls;
pub mod trust;

use shoal_refs::BranchName;
use std::{ffi::OsString, path::Path};

use anyhow::Result;

use crate::{
    agent::Agent,
    ai::IntegrationKind,
    config::{Effective, mcp, templates},
    model::Workspace,
};

pub use args::{
    add_dir_args, insert_options, model_args, restored_instruction_args, restored_system,
};
pub(crate) use checks::programs;
pub use checks::{
    NO_AGENT, check_model, check_queued_launch, ensure_available, ensure_forks,
    ensure_installed_on, ensure_known, resolve_launch, resolve_model,
};
pub use homes::{AgentHome, HomeRecords};
pub use installed::{installed, installed_agents, names};
pub use proxy::{
    Routing, agent_url, launch_proxy, proxy_defaults, proxy_ends_turns, proxy_environment,
    route_through_proxy, upstream, with_proxy_args,
};
pub use trust::{forget_repository_trust, move_repository_trust};

use shoal_protocol::transcripts::AgentEnvironment;

/// What an agent needs beyond its configured command and described
/// arguments. Each default adds nothing.
pub trait Integration: Sync {
    fn usage_account(
        &self,
        _command: &[OsString],
        _directory: &Path,
        _environment: &AgentEnvironment,
    ) -> Option<shoal_protocol::usage::Account> {
        None
    }

    fn leading_words(&self) -> LeadingWords {
        LeadingWords::Arguments
    }

    /// Arguments that register Shoal's hooks for the session of `space`'s
    /// agent and, when `proxied`, what [`Self::route_through_proxy`] points
    /// at Shoal's proxy. They inherit the space's identity.
    fn hook_args(&self, _space: AgentSpace, _proxied: bool) -> std::io::Result<Vec<OsString>> {
        Ok(Vec::new())
    }

    /// Arguments that start `servers`, each by its name, beside the MCP
    /// servers the agent's own config names.
    fn mcp_args(&self, _servers: &[(&str, &mcp::Server)]) -> Vec<OsString> {
        Vec::new()
    }

    fn routes_through_proxy(&self) -> bool {
        !self.proxy_args().is_empty()
    }

    /// Whether a response stream its proxy ends with a failure ends its
    /// turn, which the proxy then reports: for an agent with no hook of its
    /// own for a failed turn. One with a hook reports its turn's end itself,
    /// since a subagent's request may fail while the turn goes on.
    fn proxy_ends_turns(&self) -> bool {
        false
    }

    /// What its environment gets so its requests name its proxy's `key`:
    /// by default [`crate::proxy::KEY_VARIABLE`], which its proxy arguments
    /// name. `variable` reads the environment it runs with otherwise.
    fn proxy_environment(
        &self,
        key: &str,
        _variable: &dyn Fn(&str) -> Option<OsString>,
    ) -> Vec<(&'static str, OsString)> {
        vec![(crate::proxy::KEY_VARIABLE, key.into())]
    }

    fn proxy_defaults(&self) -> &'static [(&'static str, &'static str)] {
        &[]
    }

    /// Where its API is under a server root such as a gateway's, which its
    /// proxy's URL ends with when the proxy forwards to one: Claude Code
    /// names `/v1` in each request's own path, Codex in its base URL.
    fn api_path(&self) -> &'static str {
        ""
    }

    /// Where its API requests go without a proxy, which a proxy without an
    /// `upstream` forwards them to, its full base URL: by `args`, a launch's
    /// arguments with the placeholders of [`Self::hook_args`], running in
    /// `directory` with its user files under `home` and the environment
    /// `variable` reads.
    fn default_upstream(
        &self,
        _args: &[OsString],
        _directory: &Path,
        _variable: &dyn Fn(&str) -> Option<OsString>,
        _home: &Path,
    ) -> Result<String> {
        anyhow::bail!("Shoal does not know where its API requests go")
    }

    /// Arguments that only send its API requests to Shoal's proxy, for a
    /// launch Shoal gives no hooks, such as a configured resume command,
    /// with the placeholders of [`Self::hook_args`].
    fn proxy_args(&self) -> Vec<OsString> {
        Vec::new()
    }

    fn route_through_proxy(
        &self,
        _args: &mut Vec<OsString>,
        _routing: &Routing,
        _environment: &AgentEnvironment,
    ) -> Result<()> {
        Ok(())
    }

    fn trust_file(&self) -> Option<&'static trust::TrustFile> {
        None
    }

    fn wakes(&self) -> Wake {
        Wake::Never
    }

    /// Whether the agent reports its own turns to a terminal that reads the
    /// Program Status Protocol, so Shoal reports only what it knows itself.
    fn reports_program_status(&self) -> bool {
        false
    }

    /// The key that cancels the agent's running turn in its terminal and
    /// leaves it waiting for the next message, unless Shoal knows none.
    fn interrupt_key(&self) -> Option<&'static str> {
        None
    }

    fn programs(&self) -> Option<Vec<&'static str>> {
        None
    }

    fn prompt_cache(
        &self,
        _variable: &dyn Fn(&str) -> Option<OsString>,
        _home: &Path,
    ) -> Option<std::time::Duration> {
        None
    }

    fn turn_failure(&self, _event: &serde_json::Value) -> Option<crate::state::TurnFailure> {
        None
    }

    fn stated_reset(
        &self,
        _event: &serde_json::Value,
        _now: crate::time::UnixTime,
    ) -> Option<crate::time::UnixTime> {
        None
    }

    fn subagent_change(
        &self,
        _event: &serde_json::Value,
    ) -> Option<crate::protocol::SubagentChange> {
        None
    }

    fn plan_change(
        &self,
        _event: &serde_json::Value,
    ) -> Option<shoal_protocol::progress::ProgressChange> {
        None
    }

    fn tool_edit(&self, _event: &serde_json::Value) -> Option<shoal_protocol::edits::ToolEdit> {
        None
    }

    /// The files the call of an edit tool writes, by absolute path; `None`
    /// for a call whose input names none, such as a shell command's.
    fn tool_writes(&self, _event: &serde_json::Value) -> Option<Vec<std::path::PathBuf>> {
        None
    }

    fn refusal_event(&self, _event: &serde_json::Value) -> Option<refused_calls::RefusalEvent> {
        None
    }

    /// Whether the agent tool, not the user, submitted `prompt`, as one
    /// that reports a background task's completion.
    fn queued_itself(&self, _prompt: &str) -> bool {
        false
    }

    fn launch(&self) -> Launch<'_> {
        Launch::Terminal
    }
}

/// How an agent's workspace sessions and chats run.
#[derive(Clone, Copy)]
pub enum Launch<'a> {
    /// In a terminal, or in place for a chat run there.
    Terminal,
    /// Detached from any terminal, in an app such as Happy.
    App(&'a dyn detached::App),
    /// Detached from any terminal, with the execution wrapper as its Agent
    /// Client Protocol client.
    Acp,
}

impl<'a> Launch<'a> {
    /// Whether the launch leaves the process that starts it at once.
    pub fn is_detached(self) -> bool {
        !matches!(self, Self::Terminal)
    }

    /// Whether a launch resumes the agent's stopped session, rather than a
    /// restore command: the wrapper resumes it in the agent's protocol.
    pub fn resumes_sessions(self) -> bool {
        matches!(self, Self::Acp)
    }

    pub fn app(self) -> Option<&'a dyn detached::App> {
        match self {
            Self::App(app) => Some(app),
            Self::Terminal | Self::Acp => None,
        }
    }
}

/// What an agent's command makes of the words that lead the arguments a
/// start gives it, before the first that starts with `-`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeadingWords {
    /// Arguments like any other.
    Arguments,
    /// Its prompt, which a first message takes the place of.
    Prompt,
    /// Nothing, since the agent receives its prompts in its protocol.
    Unread,
}

/// The words leading `args` as one task, which leave `args`; none when
/// the first argument starts with `-`.
pub fn take_leading_words(args: &mut Vec<String>) -> Option<String> {
    let words = args.iter().take_while(|arg| !arg.starts_with('-')).count();
    if words == 0 {
        return None;
    }
    let task = args[..words].join(" ");
    args.drain(..words);
    Some(task)
}

/// How an idle agent wakes for an update, which decides whether updates are
/// pushed to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wake {
    Never,
    Hook,
    /// Its wrapper sends a prompt into its session, for an agent without a
    /// hook that can start its turn: over ACP, or typed into its terminal,
    /// where only a session the wrapper can type into wakes it.
    Prompt,
}

struct Configured;

impl Integration for Configured {}

pub fn integration(kind: IntegrationKind) -> &'static dyn Integration {
    match kind {
        IntegrationKind::Claude => &claude::Claude,
        IntegrationKind::Codex => &codex::Codex,
        IntegrationKind::Acp => &acp::Acp,
        IntegrationKind::None => &Configured,
    }
}

/// An agent an integration adds besides the AI tools, with the integration
/// that runs it and why `settings` turn that integration off, if they do;
/// pickers and completion leave the agents of one that is off out.
pub struct Added {
    pub name: &'static str,
    pub(crate) integration: &'static dyn Integration,
    off: fn(&Effective) -> Option<&'static str>,
}

pub const ADDED: &[Added] = &[
    Added {
        name: "happy-claude",
        integration: &happy::CLAUDE,
        off: happy::off,
    },
    Added {
        name: "happy-codex",
        integration: &happy::CODEX,
        off: happy::off,
    },
];

pub(crate) fn added(name: &Agent) -> Option<&'static Added> {
    ADDED.iter().find(|added| *name == added.name)
}

pub fn chat_place(name: &Agent) -> Option<&'static str> {
    let app = added(name).and_then(|added| added.integration.launch().app());
    app.map(detached::App::place)
}

pub fn agent_integration(settings: &Effective, name: &Agent) -> &'static dyn Integration {
    match settings.integration(name) {
        IntegrationKind::None => added(name).map_or(&Configured, |added| added.integration),
        kind => integration(kind),
    }
}

pub fn agent_off(settings: &Effective, name: &Agent) -> Option<&'static str> {
    if settings.turned_off(name) {
        return Some("its [agents] entry sets enabled = false");
    }
    match (settings.integration(name), added(name)) {
        (IntegrationKind::None, Some(added)) => (added.off)(settings),
        _ => None,
    }
}

/// Whether an agent `settings` launch as `name` takes the alerts that wait
/// for it before its first turn as that turn's prompt. In a terminal, its
/// first message or the wrapper's wake prompt carries them; the wrapper
/// prompts an ACP agent with them; an app takes none.
pub fn takes_waiting_alerts_first(settings: &Effective, name: &Agent) -> bool {
    match agent_integration(settings, name).launch() {
        Launch::Terminal => prompt_wake(settings.integration(name)).is_some(),
        Launch::Acp => true,
        Launch::App(_) => false,
    }
}

/// Whether Shoal can type a prompt to an agent in the terminal that starts
/// it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TypedPrompts {
    Available,
    Unavailable,
}

/// How updates reach an agent with `integration`: pushed when it wakes for
/// them.
pub(crate) fn delivery(
    integration: &dyn Integration,
    typed_prompts: TypedPrompts,
) -> templates::Delivery {
    match (integration.wakes(), integration.launch(), typed_prompts) {
        (Wake::Hook, ..) => templates::Delivery::Pushed,
        (Wake::Prompt, Launch::Acp, _) => templates::Delivery::Prompted,
        (Wake::Prompt, _, TypedPrompts::Available) => templates::Delivery::Pushed,
        (Wake::Prompt | Wake::Never, ..) => templates::Delivery::Watched,
    }
}

#[derive(Clone, Copy)]
pub struct AgentWorkspace<'a> {
    pub(crate) name: &'a str,
    pub(crate) branch: Option<&'a str>,
}

impl<'a> From<&'a Workspace> for AgentWorkspace<'a> {
    fn from(workspace: &'a Workspace) -> Self {
        Self {
            name: &workspace.name,
            branch: workspace.branch().map(BranchName::as_str),
        }
    }
}

/// The space whose agent Shoal's hooks serve: a workspace, whose agent
/// also gets the hooks and rules that need its worktree, or a chat.
#[derive(Clone, Copy)]
pub enum AgentSpace<'a> {
    Workspace(AgentWorkspace<'a>),
    Chat,
}

impl<'a> AgentSpace<'a> {
    pub(crate) fn workspace(self) -> Option<AgentWorkspace<'a>> {
        match self {
            Self::Workspace(workspace) => Some(workspace),
            Self::Chat => None,
        }
    }
}

impl<'a> From<AgentWorkspace<'a>> for AgentSpace<'a> {
    fn from(workspace: AgentWorkspace<'a>) -> Self {
        Self::Workspace(workspace)
    }
}

impl<'a> From<&'a Workspace> for AgentSpace<'a> {
    fn from(workspace: &'a Workspace) -> Self {
        Self::Workspace(workspace.into())
    }
}

pub fn hook_args(
    kind: IntegrationKind,
    space: AgentSpace,
    proxied: bool,
) -> std::io::Result<Vec<OsString>> {
    integration(kind).hook_args(space, proxied)
}

fn mcp_args(kind: IntegrationKind, servers: &mcp::Servers) -> Vec<OsString> {
    let enabled: Vec<_> = servers.enabled().collect();
    if enabled.is_empty() {
        return Vec::new();
    }
    integration(kind).mcp_args(&enabled)
}

pub fn prompt_cache(
    kind: IntegrationKind,
    variable: &dyn Fn(&str) -> Option<OsString>,
    home: &Path,
) -> Option<std::time::Duration> {
    integration(kind).prompt_cache(variable, home)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptWake {
    Always,
    /// While it idles where the hook that wakes it otherwise cannot: after
    /// an interrupted turn, which the hook does not follow, or once no hook
    /// has waited for its updates for a few minutes.
    WhenHookCannot,
}

pub fn prompt_wake(kind: IntegrationKind) -> Option<PromptWake> {
    let integration = integration(kind);
    match integration.wakes() {
        Wake::Prompt => Some(PromptWake::Always),
        Wake::Hook => Some(PromptWake::WhenHookCannot),
        Wake::Never => None,
    }
}

#[cfg(test)]
mod tests;
