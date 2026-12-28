use shoal_ids::space_ids::SpaceId;
use std::{ffi::OsString, path::PathBuf};

use clap::{Args, Subcommand};

use crate::{
    cli::{
        commands,
        leaf::{Effect, LeafCommand},
    },
    client::output::{self, Text},
    sessions::HostName,
    workers,
};
use shoal_protocol::{events::EventCursor, space_names::SpaceSelector};

#[derive(Debug, Subcommand)]
#[command(defer = true)]
pub enum InternalCommand {
    /// Stream durable workspace lifecycle events without consuming notifications.
    Events(EventsArgs),
    /// Export the environment, with a new scope token, for processes
    /// started in a space.
    Env(EnvArgs),
    /// Print the version of the state this build's daemon writes, which a
    /// hub's rollout reads of a release it staged.
    StateVersion(StateVersionArgs),
    /// Print a view's rows for the bare `shoal` picker to reload.
    MenuRows(MenuRowsArgs),
    /// Print the fzf actions that switch the bare `shoal` picker to its next view.
    MenuNext(MenuNextArgs),
    /// Print the `shoal approvals` picker's rows for it to reload.
    #[command(name = workers::APPROVAL_ROWS)]
    ApprovalRows(ApprovalRowsArgs),
    /// Decide the request a `shoal approvals` picker row names, and print the outcome.
    #[command(name = workers::APPROVAL_DECIDE)]
    ApprovalDecide(ApprovalDecideArgs),
    /// Print the overview of a space a picker previews.
    #[command(name = workers::SPACE_OVERVIEW)]
    SpaceOverview(SpaceOverviewArgs),
    /// Print the details of an entity a picker previews.
    #[command(name = workers::ENTITY_DETAILS)]
    EntityDetails(EntityDetailsArgs),
    /// Relay a report or wake wait for an agent wrapper after an upgrade.
    #[command(name = workers::PROXY_REPORT)]
    ProxyReport(ProxyReportArgs),
    /// Report the agent's turn state; Shoal's agent hooks call it.
    AgentState(AgentStateArgs),
    /// Report a turn an API error ended, with the failure the hook event of an
    /// agent with this integration names; Shoal's agent hooks call it.
    TurnFailed(TurnFailedArgs),
    /// Report a turn an interrupt ended, such as the user's interrupt key,
    /// for an agent with this integration; Shoal's agent hooks call it.
    TurnInterrupted(TurnInterruptedArgs),
    /// Report the plan that the hook event of an agent with this integration
    /// names after a plan tool call; Shoal's agent hooks call it.
    Plan(PlanArgs),
    /// Report what the tool call whose hook event of an agent with this
    /// integration stdin carries changes, and print the edits Shoal could
    /// not tell were the agent's as hook context; Shoal's agent hooks call
    /// it before and after tool calls.
    Edit(EditHookArgs),
    /// Refuse the call of an edit tool, whose hook event of an agent with
    /// this integration stdin carries, that would write in the checkout of a
    /// space without a worktree; Shoal's agent hooks call it before the tool
    /// runs.
    CheckWrites(CheckWritesArgs),
    /// Record a refused shell call of an agent with this integration that
    /// combines a `shoal` command with others, or print the note it needs
    /// after its batch, as the hook event on stdin says; Shoal's agent hooks
    /// call it.
    RefusedCall(RefusedCallArgs),
    /// Print the space's new alerts, item activity and leftover processes as
    /// hook context, reading the hook event on stdin and never failing the
    /// agent; Shoal's agent hooks run it after tool calls and when a prompt
    /// is submitted.
    Deliver(DeliverArgs),
    /// Wait for the next alerts or item activity of the workspace or
    /// chat, print them and exit 2; Shoal's Claude Code `Stop` and `StopFailure`
    /// hooks run it in the background so the update starts the idle agent's
    /// next turn.
    Wake(WakeArgs),
    /// Print which workspace a starting subagent works in as hook context;
    /// Shoal's Claude Code and Codex `SubagentStart` hooks run it.
    SubagentStart(SubagentStartArgs),
    /// Report the start or stop of a subagent, or the session start, that
    /// the hook event of an agent with this integration names; Shoal's agent
    /// hooks call it.
    Subagent(SubagentArgs),
    /// Create a child workspace for the worktree Claude Code creates and print
    /// its path; Shoal's Claude Code `WorktreeCreate` hook runs it.
    WorktreeCreate(WorktreeCreateArgs),
    /// Mark the child workspace at the worktree Claude Code removes done;
    /// Shoal's Claude Code `WorktreeRemove` hook runs it.
    WorktreeRemove(WorktreeRemoveArgs),
    /// Finish a planned merge inside its tracked execution.
    #[command(name = workers::MERGE)]
    Merge(MergeWorkerArgs),
    /// Close a terminal host's place once its workspace completes or is removed.
    #[command(name = workers::PLACE_WATCH)]
    PlaceWatch(PlaceWatchArgs),
    /// The Herdr tab watcher of earlier releases, which continues here after
    /// an upgrade.
    #[command(name = workers::HERDR_WATCH)]
    HerdrWatch(HerdrWatchArgs),
    /// Detached execution wrapper; reports the launch on stdout, then keeps tracking it.
    #[command(name = workers::DETACHED)]
    Detached(DetachedArgs),
    /// Run a `shoal run` command its caller handed over, as the daemon
    /// starts it.
    #[command(name = workers::RUNNER)]
    Runner(RunnerArgs),
    /// Follow a run this `shoal run` handed over, printing its output and
    /// exiting with its exit code.
    #[command(name = workers::FOLLOW_RUN)]
    FollowRun(FollowRunArgs),
    /// Run a tool with its configured secrets; an agent's secret launchers call it.
    #[command(name = workers::SECRET_TOOL)]
    SecretTool(SecretToolArgs),
    /// Git's remote helper for an agent's pushes, which asks the daemon
    /// before pushing; the agent's push helper launcher calls it.
    #[command(name = workers::PUSH_GATE)]
    PushGate(PushGateArgs),
    /// Git's credential helper for an agent's Git over HTTPS, which asks
    /// the daemon for the host's agent token; the agent's Git settings call
    /// it with Git's operation.
    #[command(name = workers::GIT_CREDENTIAL)]
    GitCredential(GitCredentialArgs),
    /// Run an operation the daemon started, reading its order on stdin.
    #[command(name = workers::OPERATION)]
    Operation(OperationArgs),
    /// Run the gateway, reading its startup on stdin; the daemon runs it.
    #[command(name = workers::GATEWAY)]
    Gateway(GatewayArgs),
    /// Continue the spaces of the package another joined machine moves
    /// here, or hands over as it shuts down, on stdin, as
    /// `shoal restore --from -` does, and print how it went as JSON; the
    /// daemon runs it.
    #[command(name = workers::IMPORT_MOVED)]
    ImportMoved(ImportMovedArgs),
    /// Place session files for a fork or a restored space on this machine.
    #[command(name = workers::PLACE_SESSIONS)]
    PlaceSessions(PlaceSessionsArgs),
    /// Attach this terminal, which a user on another machine views, to an
    /// agent's session as `shoal attach` would there; the daemon runs it.
    #[command(name = workers::ATTACH)]
    Attach(AttachWorkerArgs),
    /// Show a demo on this terminal, which a user on another machine views,
    /// as its host shows a place there; the daemon runs it.
    #[command(name = workers::SHOW_DEMO)]
    ShowDemo(ShowDemoArgs),
    /// Start an admitted agent queue entry; the daemon runs it.
    #[command(name = workers::QUEUE_START)]
    QueueStart(QueueStartArgs),
    /// Carry out the queued restore of the agent that ran here as
    /// `execution`; a terminal that restored this place after a restart
    /// runs it.
    #[command(name = workers::RESUME_HERE)]
    ResumeHere(ResumeHereArgs),
    /// Run a recorded space's agent, or a workspace's shell, inside the
    /// place `host` opened for it.
    #[command(name = workers::PLACE)]
    Place(PlaceWorkerArgs),
    /// Tracked agent inside a new place; consumes recovery records once started.
    #[command(name = workers::SESSION)]
    Session(SessionArgs),
    /// A demo's wrapper, restarting its command until the demo is stopped.
    #[command(name = workers::DEMO)]
    Demo(DemoWorkerArgs),
    /// Place a demo the daemon starts through a terminal host.
    #[command(name = workers::PLACE_DEMO)]
    PlaceDemo(PlaceDemoArgs),
    /// Run the command a launch file carries, deleting the file first; hosts
    /// that cannot set a place's environment type it into the place.
    #[command(name = workers::LAUNCH)]
    Launch(LaunchArgs),
    /// Continue an agent's wrapper from the installed binary, which an
    /// upgrade put in place of its own, over the daemon connection it hands over.
    #[command(name = workers::TAKE_OVER)]
    TakeOver(TakeOverArgs),
    /// Copy the main checkout's ignored files inside tracked setup, then run setup.
    #[command(name = workers::COPY_IGNORED)]
    CopyIgnored(CopyIgnoredArgs),
}

#[derive(Debug, Args)]
pub struct EventsArgs {
    /// Keep the stream open as the daemon records new events.
    #[arg(long)]
    pub follow: bool,
    /// Replay events after this event ID.
    #[arg(long = "since")]
    pub after: Option<EventCursor>,
}

#[derive(Debug, Args)]
pub struct EnvArgs {
    pub space: Option<SpaceSelector>,
    /// Revoke a previously exported scope token.
    #[arg(long)]
    pub revoke: Option<shoal_protocol::scope_tokens::ScopeToken>,
}

#[derive(Debug, Args)]
pub struct MenuRowsArgs {
    pub view: commands::menu::View,
}

#[derive(Debug, Args)]
pub struct StateVersionArgs {}

#[derive(Debug, Args)]
pub struct MenuNextArgs {}

#[derive(Debug, Args)]
pub struct ApprovalRowsArgs {
    #[arg(long)]
    pub space: Option<SpaceSelector>,
}

#[derive(Debug, Args)]
pub struct ApprovalDecideArgs {
    pub decision: crate::cli::args::approvals::Decision,
    pub row: String,
}

#[derive(Debug, Args)]
pub struct SpaceOverviewArgs {
    /// The space's ID, as a picker's row names it.
    pub space: String,
}

#[derive(Debug, Args)]
pub struct EntityDetailsArgs {
    /// The space whose repository an item without one is in.
    #[arg(long)]
    pub space: Option<SpaceSelector>,
    /// The entity's selector, as a picker's row names it.
    pub entity: shoal_selectors::Selector,
}

#[derive(Debug, Args)]
pub struct ProxyReportArgs {
    pub report: String,
}

#[derive(Debug, Args)]
pub struct AgentStateArgs {
    pub state: crate::state::AgentState,
    /// The integration of an agent whose turn this idle report ends,
    /// which reads how long the agent's prompt cache lives.
    #[arg(long, value_name = "INTEGRATION")]
    pub ends_turn: Option<crate::ai::IntegrationKind>,
    /// Workspace or chat to report for; defaults to the chat this runs
    /// in, else the caller's own or the current workspace.
    #[arg(long)]
    pub space: Option<SpaceSelector>,
}

#[derive(Debug, Args)]
pub struct TurnFailedArgs {
    /// The integration whose hook event stdin carries.
    #[arg(long)]
    pub integration: crate::ai::IntegrationKind,
    /// Workspace or chat to report for; defaults to the chat this runs
    /// in, else the caller's own or the current workspace.
    #[arg(long)]
    pub space: Option<SpaceSelector>,
}

#[derive(Debug, Args)]
pub struct TurnInterruptedArgs {
    /// The integration whose hook event stdin carries.
    #[arg(long)]
    pub integration: crate::ai::IntegrationKind,
    /// Workspace or chat to report for; defaults to the chat this runs
    /// in, else the caller's own or the current workspace.
    #[arg(long)]
    pub space: Option<SpaceSelector>,
}

#[derive(Debug, Args)]
pub struct PlanArgs {
    /// The integration whose hook event stdin carries.
    #[arg(long)]
    pub integration: crate::ai::IntegrationKind,
    /// Workspace or chat to report for; defaults to the chat this runs
    /// in, else the caller's own or the current workspace.
    #[arg(long)]
    pub space: Option<SpaceSelector>,
}

#[derive(Debug, Args)]
pub struct EditHookArgs {
    /// The integration whose hook event stdin carries.
    #[arg(long)]
    pub integration: crate::ai::IntegrationKind,
}

#[derive(Debug, Args)]
pub struct CheckWritesArgs {
    /// The integration whose hook event stdin carries.
    #[arg(long)]
    pub integration: crate::ai::IntegrationKind,
}

#[derive(Debug, Args)]
pub struct RefusedCallArgs {
    /// The integration whose hook event stdin carries.
    #[arg(long)]
    pub integration: crate::ai::IntegrationKind,
}

#[derive(Debug, Args)]
pub struct DeliverArgs {
    /// The integration whose hook event stdin carries.
    #[arg(long)]
    pub integration: crate::ai::IntegrationKind,
}

#[derive(Debug, Args)]
pub struct WakeArgs {
    /// The agent's process ID; the hook ends when that process exits.
    #[arg(long)]
    pub agent: u32,
    /// Workspace or chat whose updates to wait for; defaults to the
    /// agent's own.
    #[arg(long, hide = true)]
    pub space: Option<SpaceSelector>,
    /// The workspace the wake hook of an earlier release names when an
    /// upgrade hands its wait over to this one.
    #[arg(
        long = "workspace",
        hide = true,
        conflicts_with = "space",
        requires = "resume"
    )]
    pub handed_over: Option<SpaceSelector>,
    /// Continue a wait across a daemon restart, as the installed release
    /// does after an upgrade restarted the daemon.
    #[arg(long, hide = true)]
    pub resume: bool,
}

#[derive(Debug, Args)]
pub struct SubagentStartArgs {}

#[derive(Debug, Args)]
pub struct SubagentArgs {
    /// The integration whose hook event stdin carries.
    #[arg(long)]
    pub integration: crate::ai::IntegrationKind,
    /// Workspace or chat to report for; defaults to the chat this runs
    /// in, else the caller's own or the current workspace.
    #[arg(long)]
    pub space: Option<SpaceSelector>,
}

#[derive(Debug, Args)]
pub struct WorktreeCreateArgs {}

#[derive(Debug, Args)]
pub struct WorktreeRemoveArgs {}

#[derive(Debug, Args)]
pub struct MergeWorkerArgs {
    /// Where to write what it merged, or why it could not.
    #[arg(long)]
    pub result: PathBuf,
    pub plan: String,
}

#[derive(Debug, Args)]
pub struct PlaceWatchArgs {
    pub host: HostName,
    pub workspace: SpaceId,
    pub place: String,
    /// What told the place apart when the watch began.
    #[arg(long)]
    pub instance: Option<String>,
    /// The HEAD of the kept completion the watch began under.
    #[arg(long)]
    pub kept_at: Option<String>,
}

#[derive(Debug, Args)]
pub struct HerdrWatchArgs {
    pub workspace: SpaceId,
    pub tab: String,
}

#[derive(Debug, Args)]
pub struct DetachedArgs {
    pub workspace: SpaceId,
    #[arg(long)]
    pub log: PathBuf,
    #[arg(long, value_parser = agent)]
    pub agent: Option<crate::agent::Agent>,
    #[command(flatten)]
    pub model: crate::cli::args::ModelArgs,
    /// The mode the agent started in.
    #[arg(long, default_value_t = crate::config::modes::ModeName::DEFAULT)]
    pub mode: crate::config::modes::ModeName,
    /// The `--permission` narrowing it started with, as JSON.
    #[arg(long, value_parser = narrowing, default_value = "{}")]
    pub narrowing: crate::config::permissions::PermissionsConfig,
    /// The agent begins a new session, opened as this says.
    #[arg(long)]
    pub new_session: Option<shoal_protocol::executions::NewSession>,
    /// It runs a CI job the daemon's runner claimed.
    #[arg(long)]
    pub job: bool,
    /// The fifo of the CI job's jobserver, which the wrapper makes.
    #[arg(long, requires = "job")]
    pub jobserver: Option<PathBuf>,
    /// The socket the wrapper serves the CI job's runner the container
    /// runtime's API on.
    #[arg(long, requires_all = ["job", "engine_upstream"])]
    pub engine_socket: Option<PathBuf>,
    /// The runtime's own socket, where the wrapper forwards the API.
    #[arg(long, requires = "engine_socket")]
    pub engine_upstream: Option<PathBuf>,
    /// The executions whose saved agents and commands its agent takes once
    /// it starts.
    #[arg(long)]
    pub restores: Vec<shoal_ids::execution_ids::ExecutionId>,
    /// The file that says how to start the session of the agent the wrapper
    /// serves as its ACP client.
    #[arg(long)]
    pub acp: Option<PathBuf>,
    #[arg(last = true, required = true)]
    pub command: Vec<OsString>,
}

#[derive(Debug, Args)]
pub struct RunnerArgs {
    pub run: shoal_ids::run_ids::RunId,
    pub workspace: SpaceId,
    /// The file to write the run's result to before reporting it.
    #[arg(long)]
    pub result: PathBuf,
    /// The run's command key, as JSON.
    #[arg(long, value_parser = command_key)]
    pub key: shoal_protocol::runs::CommandKey,
    /// What the configured command runs as, as JSON.
    #[arg(long, value_parser = configured)]
    pub configured: Option<shoal_protocol::runs::Configured>,
    /// Run it at once, whatever the limits.
    #[arg(long)]
    pub now: bool,
    /// The directory inside the worktree that a direct command runs in.
    #[arg(long)]
    pub directory: Option<PathBuf>,
    /// When a run a package carried here first asked for admission on the
    /// machine it left, in seconds since the Unix epoch.
    #[arg(long, value_parser = unix_time)]
    pub arrived_at: Option<shoal_protocol::time::UnixTime>,
    #[arg(last = true, required = true)]
    pub command: Vec<OsString>,
}

#[derive(Debug, Args)]
pub struct FollowRunArgs {
    pub run: shoal_ids::run_ids::RunId,
    /// The file the run's standard output goes to.
    #[arg(long)]
    pub stdout: PathBuf,
    /// The file the run's standard error goes to.
    #[arg(long)]
    pub stderr: PathBuf,
}

#[derive(Debug, Args)]
pub struct SecretToolArgs {
    pub launchers: PathBuf,
    pub tool: String,
    #[arg(last = true)]
    pub args: Vec<OsString>,
}

#[derive(Debug, Args)]
pub struct PushGateArgs {
    pub remote: String,
    pub url: String,
}

#[derive(Debug, Args)]
pub struct GitCredentialArgs {
    pub operation: String,
}

#[derive(Debug, Args)]
pub struct OperationArgs {}

#[derive(Debug, Args)]
pub struct GatewayArgs {}

#[derive(Debug, Args)]
pub struct ImportMovedArgs {
    /// The move's ticket, which the claims of its spaces carry; a copy
    /// has none.
    #[arg(long)]
    pub ticket: Option<shoal_ids::move_tickets::MoveTicket>,
    /// Claim its space as a takeover from the package the hub keeps.
    #[arg(long, conflicts_with = "ticket")]
    pub takeover: bool,
    /// Leave the agents stopped for a later shoal resume.
    #[arg(long)]
    pub no_resume: bool,
}

#[derive(Debug, Args)]
pub struct PlaceSessionsArgs {
    /// Read a restored space from stdin instead of a fork's session files.
    #[arg(long, conflicts_with = "repository")]
    pub restored: bool,
    /// The repository whose settings describe the agents; the global
    /// config's without one.
    #[arg(long)]
    pub repository: Option<shoal_ids::repository_ids::RepositoryId>,
}

#[derive(Debug, Args)]
pub struct AttachWorkerArgs {
    pub space: SpaceId,
    /// What the user's terminal asks for, as JSON.
    #[arg(long, value_parser = viewer)]
    pub viewer: shoal_protocol::attaching::Viewer,
    /// This machine's name.
    #[arg(long)]
    pub machine: String,
    /// The descriptor to write the chosen session's name to.
    #[arg(long)]
    pub report: i32,
}

#[derive(Debug, Args)]
pub struct ShowDemoArgs {
    pub name: String,
    /// The place the demo runs in, as JSON.
    #[arg(long, value_parser = place)]
    pub place: crate::sessions::Origin,
    /// This machine's name.
    #[arg(long)]
    pub machine: String,
    /// The label the user's app for the place's host reports.
    #[arg(long)]
    pub app: Option<String>,
}

#[derive(Debug, Args)]
pub struct QueueStartArgs {
    pub entry: shoal_ids::queue_entry_ids::QueueEntryId,
}

#[derive(Debug, Args)]
pub struct ResumeHereArgs {
    pub execution: shoal_ids::execution_ids::ExecutionId,
}

#[derive(Debug, Args)]
pub struct SessionArgs {
    pub space: SpaceId,
    #[arg(value_parser = agent)]
    pub agent: crate::agent::Agent,
    #[command(flatten)]
    pub model: crate::cli::args::ModelArgs,
    /// The mode the agent started in.
    #[arg(long, default_value_t = crate::config::modes::ModeName::DEFAULT)]
    pub mode: crate::config::modes::ModeName,
    /// The `--permission` narrowing it started with, as JSON.
    #[arg(long, value_parser = narrowing, default_value = "{}")]
    pub narrowing: crate::config::permissions::PermissionsConfig,
    /// The agent begins a new session, opened as this says.
    #[arg(long)]
    pub new_session: Option<shoal_protocol::executions::NewSession>,
    /// The executions whose saved agents and commands the agent restores.
    #[arg(long)]
    pub restores: Vec<shoal_ids::execution_ids::ExecutionId>,
    /// The host that opened the place.
    #[arg(long)]
    pub host: HostName,
    /// Close the place of this host once the workspace is done.
    #[arg(long)]
    pub close_in: Option<HostName>,
    /// The user restores the agent by hand.
    #[arg(long)]
    pub manual: bool,
    #[arg(last = true, required = true)]
    pub command: Vec<OsString>,
}

#[derive(Debug, Args)]
pub struct DemoWorkerArgs {
    pub workspace: SpaceId,
    #[arg(long)]
    pub launch: String,
    #[arg(last = true, required = true)]
    pub command: Vec<OsString>,
}

#[derive(Debug, Args)]
pub struct PlaceDemoArgs {
    pub workspace: SpaceId,
    /// The demo, as JSON.
    #[arg(long)]
    pub demo: String,
    #[arg(last = true, required = true)]
    pub command: Vec<OsString>,
}

#[derive(Debug, Args)]
pub struct LaunchArgs {
    pub file: PathBuf,
}

#[derive(Debug, Args)]
pub struct TakeOverArgs {
    pub workspace: SpaceId,
    #[arg(long, value_parser = agent)]
    pub agent: crate::agent::Agent,
    #[command(flatten)]
    pub model: crate::cli::args::ModelArgs,
    /// The mode the agent started in.
    #[arg(long, default_value_t = crate::config::modes::ModeName::DEFAULT)]
    pub mode: crate::config::modes::ModeName,
    /// The `--permission` narrowing it started with, as JSON.
    #[arg(long, value_parser = narrowing, default_value = "{}")]
    pub narrowing: crate::config::permissions::PermissionsConfig,
    /// The descriptor of the wrapper's daemon connection.
    #[arg(long)]
    pub connection: i32,
    /// The agent as the daemon saved it, as JSON.
    #[arg(long, value_parser = saved)]
    pub saved: Option<Box<crate::execution::recovery::LastSession>>,
    /// The log a detached agent writes to.
    #[arg(long)]
    pub log: Option<PathBuf>,
    /// The command of the agent's launch that began its session, if any.
    #[arg(last = true)]
    pub first_launch: Vec<std::ffi::OsString>,
}

#[derive(Debug, Args)]
pub struct CopyIgnoredArgs {
    /// A gitignore-style pattern of entries to leave out; repeatable.
    #[arg(long)]
    pub exclude: Vec<String>,
    #[arg(last = true)]
    pub setup_cmd: Option<PathBuf>,
}

/// The agent a worker runs, which Shoal recorded and passes on unchecked.
fn agent(name: &str) -> Result<crate::agent::Agent, String> {
    Ok(crate::agent::Agent::unchecked(name.to_owned()))
}

fn viewer(json: &str) -> Result<shoal_protocol::attaching::Viewer, String> {
    serde_json::from_str(json).map_err(|error| error.to_string())
}

fn place(json: &str) -> Result<crate::sessions::Origin, String> {
    serde_json::from_str(json).map_err(|error| error.to_string())
}

fn command_key(json: &str) -> Result<shoal_protocol::runs::CommandKey, String> {
    serde_json::from_str(json).map_err(|error| error.to_string())
}

fn unix_time(seconds: &str) -> Result<shoal_protocol::time::UnixTime, String> {
    let seconds = seconds
        .parse()
        .map_err(|error: std::num::ParseIntError| error.to_string())?;
    Ok(shoal_protocol::time::UnixTime::from_seconds(seconds))
}

fn configured(json: &str) -> Result<shoal_protocol::runs::Configured, String> {
    serde_json::from_str(json).map_err(|error| error.to_string())
}

fn narrowing(json: &str) -> Result<crate::config::permissions::PermissionsConfig, String> {
    serde_json::from_str(json).map_err(|error| error.to_string())
}

fn saved(json: &str) -> Result<Box<crate::execution::recovery::LastSession>, String> {
    serde_json::from_str(json).map_err(|error| error.to_string())
}

#[derive(Debug, Args)]
pub struct PlaceWorkerArgs {
    /// The host whose place this worker runs in; none for an agent that
    /// runs its own way.
    #[arg(long)]
    pub host: Option<HostName>,
    /// Close the place once its workspace is done.
    #[arg(long)]
    pub close_when_done: bool,
    /// The place was opened focused, showing the space's session.
    #[arg(long)]
    pub focused: bool,
    #[arg(env = crate::env::PLACE_PLAN, hide_env_values = true)]
    pub plan: String,
}

macro_rules! internal {
    ($name:expr) => {
        &["internal", $name]
    };
}

impl LeafCommand for EventsArgs {
    const PATH: &'static [&'static str] = internal!("events");
    const EFFECT: Effect = Effect::Read;
    type Output = shoal_protocol::events::EventItem;
}

impl LeafCommand for EnvArgs {
    const PATH: &'static [&'static str] = internal!("env");
    const EFFECT: Effect = Effect::Read;
    type Output = output::spaces::Environment;
}

impl LeafCommand for MenuRowsArgs {
    const PATH: &'static [&'static str] = internal!("menu-rows");
    const EFFECT: Effect = Effect::Read;
    type Output = Text;
}

impl LeafCommand for StateVersionArgs {
    const PATH: &'static [&'static str] = internal!("state-version");
    const EFFECT: Effect = Effect::Read;
    type Output = Text;
}

impl LeafCommand for MenuNextArgs {
    const PATH: &'static [&'static str] = internal!("menu-next");
    const EFFECT: Effect = Effect::Read;
    type Output = Text;
}

impl LeafCommand for ApprovalRowsArgs {
    const PATH: &'static [&'static str] = internal!(workers::APPROVAL_ROWS);
    const EFFECT: Effect = Effect::Read;
    type Output = Text;
}

impl LeafCommand for ApprovalDecideArgs {
    const PATH: &'static [&'static str] = internal!(workers::APPROVAL_DECIDE);
    const EFFECT: Effect = Effect::Action;
    type Output = shoal_protocol::approvals::ApprovalRequest;
}

impl LeafCommand for SpaceOverviewArgs {
    const PATH: &'static [&'static str] = internal!(workers::SPACE_OVERVIEW);
    const EFFECT: Effect = Effect::Read;
    type Output = Text;
}

impl LeafCommand for EntityDetailsArgs {
    const PATH: &'static [&'static str] = internal!(workers::ENTITY_DETAILS);
    const EFFECT: Effect = Effect::Read;
    type Output = Text;
}

impl LeafCommand for ProxyReportArgs {
    const PATH: &'static [&'static str] = internal!(workers::PROXY_REPORT);
    const EFFECT: Effect = Effect::Action;
    type Output = Text;
}

impl LeafCommand for AgentStateArgs {
    const PATH: &'static [&'static str] = internal!("agent-state");
    const EFFECT: Effect = Effect::Action;
    type Output = shoal_protocol::model::AgentStatus;
}

impl LeafCommand for TurnFailedArgs {
    const PATH: &'static [&'static str] = internal!("turn-failed");
    const EFFECT: Effect = Effect::Action;
    type Output = shoal_protocol::model::AgentStatus;
}

impl LeafCommand for TurnInterruptedArgs {
    const PATH: &'static [&'static str] = internal!("turn-interrupted");
    const EFFECT: Effect = Effect::Action;
    type Output = shoal_protocol::model::AgentStatus;
}

impl LeafCommand for PlanArgs {
    const PATH: &'static [&'static str] = internal!("plan");
    const EFFECT: Effect = Effect::Action;
    type Output = Text;
}

impl LeafCommand for EditHookArgs {
    const PATH: &'static [&'static str] = internal!("edit");
    const EFFECT: Effect = Effect::Action;
    type Output = Text;
}

impl LeafCommand for CheckWritesArgs {
    const PATH: &'static [&'static str] = internal!("check-writes");
    const EFFECT: Effect = Effect::Read;
    type Output = Text;
}

impl LeafCommand for RefusedCallArgs {
    const PATH: &'static [&'static str] = internal!("refused-call");
    const EFFECT: Effect = Effect::Action;
    type Output = Text;
}

impl LeafCommand for DeliverArgs {
    const PATH: &'static [&'static str] = internal!("deliver");
    const EFFECT: Effect = Effect::Action;
    type Output = Text;
}

impl LeafCommand for WakeArgs {
    const PATH: &'static [&'static str] = internal!("wake");
    const EFFECT: Effect = Effect::Action;
    type Output = Text;
}

impl LeafCommand for SubagentStartArgs {
    const PATH: &'static [&'static str] = internal!("subagent-start");
    const EFFECT: Effect = Effect::Action;
    type Output = Text;
}

impl LeafCommand for SubagentArgs {
    const PATH: &'static [&'static str] = internal!("subagent");
    const EFFECT: Effect = Effect::Action;
    type Output = Text;
}

impl LeafCommand for WorktreeCreateArgs {
    const PATH: &'static [&'static str] = internal!("worktree-create");
    const EFFECT: Effect = Effect::Action;
    type Output = Text;
}

impl LeafCommand for WorktreeRemoveArgs {
    const PATH: &'static [&'static str] = internal!("worktree-remove");
    const EFFECT: Effect = Effect::Action;
    type Output = shoal_protocol::model::Completion;
}

impl LeafCommand for MergeWorkerArgs {
    const PATH: &'static [&'static str] = internal!(workers::MERGE);
    const EFFECT: Effect = Effect::Action;
    type Output = Text;
}

impl LeafCommand for PlaceWatchArgs {
    const PATH: &'static [&'static str] = internal!(workers::PLACE_WATCH);
    const EFFECT: Effect = Effect::Read;
    type Output = Text;
}

impl LeafCommand for HerdrWatchArgs {
    const PATH: &'static [&'static str] = internal!(workers::HERDR_WATCH);
    const EFFECT: Effect = Effect::Read;
    type Output = Text;
}

impl LeafCommand for DetachedArgs {
    const PATH: &'static [&'static str] = internal!(workers::DETACHED);
    const EFFECT: Effect = Effect::Action;
    type Output = shoal_protocol::protocol::Launched;
}

impl LeafCommand for RunnerArgs {
    const PATH: &'static [&'static str] = internal!(workers::RUNNER);
    const EFFECT: Effect = Effect::Action;
    type Output = Text;
}

impl LeafCommand for FollowRunArgs {
    const PATH: &'static [&'static str] = internal!(workers::FOLLOW_RUN);
    const EFFECT: Effect = Effect::Action;
    type Output = Text;
}

impl LeafCommand for SecretToolArgs {
    const PATH: &'static [&'static str] = internal!(workers::SECRET_TOOL);
    const EFFECT: Effect = Effect::Read;
    type Output = Text;
}

impl LeafCommand for PushGateArgs {
    const PATH: &'static [&'static str] = internal!(workers::PUSH_GATE);
    const EFFECT: Effect = Effect::Action;
    type Output = Text;
}

impl LeafCommand for GitCredentialArgs {
    const PATH: &'static [&'static str] = internal!(workers::GIT_CREDENTIAL);
    const EFFECT: Effect = Effect::Read;
    type Output = Text;
}

impl LeafCommand for OperationArgs {
    const PATH: &'static [&'static str] = internal!(workers::OPERATION);
    const EFFECT: Effect = Effect::Action;
    type Output = Text;
}

impl LeafCommand for GatewayArgs {
    const PATH: &'static [&'static str] = internal!(workers::GATEWAY);
    const EFFECT: Effect = Effect::Action;
    type Output = Text;
}

impl LeafCommand for ImportMovedArgs {
    const PATH: &'static [&'static str] = internal!(workers::IMPORT_MOVED);
    const EFFECT: Effect = Effect::Action;
    type Output = shoal_protocol::transfer::ImportedMove;
}

impl LeafCommand for PlaceWorkerArgs {
    const PATH: &'static [&'static str] = internal!(workers::PLACE);
    const EFFECT: Effect = Effect::Action;
    type Output = output::starts::Started;
}

impl LeafCommand for PlaceSessionsArgs {
    const PATH: &'static [&'static str] = internal!(workers::PLACE_SESSIONS);
    const EFFECT: Effect = Effect::Read;
    type Output = Text;
}

impl LeafCommand for AttachWorkerArgs {
    const PATH: &'static [&'static str] = internal!(workers::ATTACH);
    const EFFECT: Effect = Effect::Read;
    type Output = crate::model::QueueEntry;
}

impl LeafCommand for ShowDemoArgs {
    const PATH: &'static [&'static str] = internal!(workers::SHOW_DEMO);
    const EFFECT: Effect = Effect::Read;
    type Output = Text;
}

impl LeafCommand for QueueStartArgs {
    const PATH: &'static [&'static str] = internal!(workers::QUEUE_START);
    const EFFECT: Effect = Effect::Action;
    type Output = Text;
}

impl LeafCommand for ResumeHereArgs {
    const PATH: &'static [&'static str] = internal!(workers::RESUME_HERE);
    const EFFECT: Effect = Effect::Action;
    type Output = Text;
}

impl LeafCommand for SessionArgs {
    const PATH: &'static [&'static str] = internal!(workers::SESSION);
    const EFFECT: Effect = Effect::Action;
    type Output = Text;
}

impl LeafCommand for DemoWorkerArgs {
    const PATH: &'static [&'static str] = internal!(workers::DEMO);
    const EFFECT: Effect = Effect::Action;
    type Output = Text;
}

impl LeafCommand for PlaceDemoArgs {
    const PATH: &'static [&'static str] = internal!(workers::PLACE_DEMO);
    const EFFECT: Effect = Effect::Action;
    type Output = Text;
}

impl LeafCommand for LaunchArgs {
    const PATH: &'static [&'static str] = internal!(workers::LAUNCH);
    const EFFECT: Effect = Effect::Action;
    type Output = Text;
}

impl LeafCommand for TakeOverArgs {
    const PATH: &'static [&'static str] = internal!(workers::TAKE_OVER);
    const EFFECT: Effect = Effect::Action;
    type Output = Text;
}

impl LeafCommand for CopyIgnoredArgs {
    const PATH: &'static [&'static str] = internal!(workers::COPY_IGNORED);
    const EFFECT: Effect = Effect::Action;
    type Output = Text;
}
