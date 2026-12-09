//! The proxy a tracked agent's wrapper runs.
use anyhow::Context;
use anyhow::Result;
use shoal_core::paths::StateFiles as _;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::executions::{LimitKey, UpstreamAccount, UpstreamApi, UpstreamLimit};
use shoal_protocol::{space_names::SpaceSelector, time::UnixTime};
use std::collections::HashMap;

use crate::client::connection::CommandPaths;

/// The proxy a tracked agent's wrapper runs while the agent does, at `url`.
pub(crate) struct Running {
    pub(crate) url: String,
    /// Where it forwards requests, which a restore compares with where its
    /// command's would go.
    pub(crate) upstream: String,
    /// The key the agent names in [`shoal_core::proxy::KEY_HEADER`], which the proxy answers
    /// only with.
    pub(crate) key: String,
    /// The upstream and account of the key the proxy sends in place of the
    /// agent's own login, which its upstream limits belong to.
    account: Option<UpstreamAccount>,
    /// A directory only the user can read, for what the agent's launch
    /// must keep off its command line; gone with the proxy.
    private: tempfile::TempDir,
    serving: tokio::task::JoinHandle<std::io::Result<()>>,
    /// What the proxy reports, until [`Running::report_turns`] takes it.
    events: Option<tokio::sync::mpsc::UnboundedReceiver<shoal_proxy::Event>>,
    reporting: Option<tokio::task::JoinHandle<()>>,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.serving.abort();
        if let Some(reporting) = &self.reporting {
            reporting.abort();
        }
    }
}

impl Running {
    /// A directory only the user can read, which lasts as the proxy does.
    pub(crate) fn private_dir(&self) -> &std::path::Path {
        self.private.path()
    }

    /// Tell the daemon what the proxy learns for the agent `execution` runs in
    /// `workspace`: the retries it waits to make, its upstream's resets and
    /// limits, and its subagents' requests. When `ends_turns`, a failure it
    /// gave up on inside a response stream ends the turn, which the daemon may
    /// retry. Only an agent that reports no failed turn itself takes such a
    /// failure as its turn's end, since a subagent's request may fail while
    /// the turn goes on.
    pub(crate) fn report_turns(
        &mut self,
        paths: &CommandPaths,
        workspace: &SpaceId,
        execution: &ExecutionId,
        ends_turns: bool,
    ) {
        if let Some(events) = self.events.take() {
            let reporter = Reporter {
                paths: paths.clone(),
                workspace: workspace.to_owned(),
                execution: execution.to_owned(),
                ends_turns,
                account: self.account.clone(),
                refused_requests: paths.refused_requests(),
                sent: Sent::default(),
                now: UnixTime::now,
            };
            self.reporting = Some(tokio::spawn(reporter.run(events)));
        }
    }
}

/// The binary an agent's wrapper started from, and whether an upgraded
/// daemon refused its protocol. After that, its reports go to the installed
/// release at once, rather than to a call bound to fail.
pub(super) struct Origin {
    executable: crate::installed::Executable,
    upgraded: std::sync::atomic::AtomicBool,
}

impl Origin {
    pub(super) fn at(executable: crate::installed::Executable) -> Self {
        Self {
            executable,
            upgraded: std::sync::atomic::AtomicBool::new(false),
        }
    }
}

/// Send a wrapper's `report` to the daemon, through the installed release
/// when an upgrade changed the daemon's protocol under this wrapper;
/// whether the daemon took it.
pub(crate) async fn send_report(
    paths: &CommandPaths,
    report: crate::protocol::AgentMethod,
) -> bool {
    send_from(paths, origin(), report).await
}

/// [`send_report`] from the wrapper `origin` describes.
pub(super) async fn send_from(
    paths: &CommandPaths,
    origin: &Origin,
    report: crate::protocol::AgentMethod,
) -> bool {
    use std::sync::atomic::Ordering;
    let Ok(json) = serde_json::to_string(&report) else {
        return false;
    };
    if !origin.upgraded.load(Ordering::Relaxed) {
        match crate::client::agents::report(paths, report).await {
            Ok(()) => return true,
            Err(error) if error.is::<shoal_protocol::connection::ProtocolMismatch>() => {
                origin.upgraded.store(true, Ordering::Relaxed);
            }
            Err(_) => return false,
        }
    }
    relay(paths, &origin.executable, &json).await
}

/// The wrapper's own [`Origin`], the binary it started from.
fn origin() -> &'static Origin {
    static ORIGIN: std::sync::OnceLock<Origin> = std::sync::OnceLock::new();
    ORIGIN.get_or_init(|| Origin::at(crate::installed::started().clone()))
}

/// Hand `report`, a proxy report's JSON, to the binary installed over
/// `executable`, whose protocol the upgraded daemon speaks; whether it sent
/// it. Nothing runs when nothing replaced it.
async fn relay(
    paths: &CommandPaths,
    executable: &crate::installed::Executable,
    report: &str,
) -> bool {
    let Some(installed) = executable.installed() else {
        return false;
    };
    let worker = crate::workers::Worker::ProxyReport { report };
    let Ok(argv) = crate::workers::internal_command(paths, true, worker) else {
        return false;
    };
    let mut relay = tokio::process::Command::new(installed);
    crate::env::hand_down(relay.as_std_mut());
    relay
        .args(&argv[1..])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .await
        .is_ok_and(|status| status.success())
}

/// Send `report`, the JSON of a report a wrapper of an older release could
/// not, as the `proxy-report` worker does. Only the wrapper's own reports,
/// its proxy's and the keys its agent reads and Shoal types, go through it.
pub async fn send_relayed(paths: &CommandPaths, report: &str) -> Result<i32> {
    use crate::protocol::AgentMethod;
    let report: AgentMethod = serde_json::from_str(report).map_err(anyhow::Error::from)?;
    anyhow::ensure!(
        matches!(
            report,
            AgentMethod::ReportProxyRetry { .. }
                | AgentMethod::ReportSubagentRequest { .. }
                | AgentMethod::ReportUpstreamReset { .. }
                | AgentMethod::ReportUpstreamLimit { .. }
                | AgentMethod::ReportUpstreamAnswered { .. }
                | AgentMethod::ReportTurnFailure {
                    execution: Some(_),
                    ..
                }
                | AgentMethod::ReportInput { .. }
                | AgentMethod::ReportTyping { .. }
        ),
        "the proxy-report worker sends only a wrapper's reports"
    );
    crate::client::agents::report(paths, report).await?;
    Ok(0)
}

/// Tell the daemon to forget what the proxy of `execution` in `workspace`
/// reported once another replaces it or none runs: the retry it waited to
/// make and its upstream's reset and limit; whether the daemon took each.
/// A report that fails leaves them to the execution's end.
pub(crate) async fn forget_reports(
    paths: &CommandPaths,
    workspace: &SpaceId,
    execution: &ExecutionId,
) -> bool {
    use crate::protocol::AgentMethod;
    let retry = AgentMethod::ReportProxyRetry {
        workspace: SpaceSelector::id(workspace),
        execution: execution.to_owned(),
        retry: None,
    };
    let reset = AgentMethod::ReportUpstreamReset {
        workspace: SpaceSelector::id(workspace),
        execution: execution.to_owned(),
        resets_at: None,
    };
    let limit = AgentMethod::ReportUpstreamLimit {
        workspace: SpaceSelector::id(workspace),
        execution: execution.to_owned(),
        limit: None,
    };
    let (retry, reset, limit) = tokio::join!(
        send_report(paths, retry),
        send_report(paths, reset),
        send_report(paths, limit)
    );
    retry && reset && limit
}

/// Reports what a proxied agent's proxy learns to the daemon.
pub(super) struct Reporter {
    pub(super) paths: CommandPaths,
    pub(super) workspace: SpaceId,
    pub(super) execution: ExecutionId,
    /// Whether a failure stream ends the agent's turn.
    pub(super) ends_turns: bool,
    /// The upstream and account the proxy sends its own key to, if any.
    pub(super) account: Option<UpstreamAccount>,
    /// Where the requests a limit refused are kept.
    pub(super) refused_requests: std::path::PathBuf,
    /// What the daemon last took, so nothing is cleared that was never
    /// shown and the same reset is not sent again; a report it did not take
    /// goes again with the next event.
    pub(super) sent: Sent,
    /// The time now, which reset and retry times count from.
    pub(super) now: fn() -> UnixTime,
}

/// What the upstream said of how long it refuses requests: the latest end
/// it named, and its `Retry-After` alone.
#[derive(Default)]
struct Waits {
    wait: Option<std::time::Duration>,
    retry_after: Option<std::time::Duration>,
}

/// What a [`Reporter`] last told the daemon.
#[derive(Default)]
pub(super) struct Sent {
    /// Whether it shows a retry the proxy waits to make.
    retry: bool,
    /// When the upstream refuses requests until.
    reset: Option<UnixTime>,
    /// The limits the upstream is under, by their key, with when each was
    /// sent.
    limits: HashMap<LimitKey, (UpstreamLimit, UnixTime)>,
    /// When an answer of the upstream's was last sent, by its key.
    answered: HashMap<LimitKey, UnixTime>,
    /// When a subagent's request was last sent.
    subagent_request: Option<UnixTime>,
}

/// How often a limit the proxy keeps meeting is sent again. The daemon then
/// counts a limit without a named end from when it was last met, and learns
/// again one it lost in a restart.
const LIMIT_RESENT_AFTER: std::time::Duration = std::time::Duration::from_secs(60);

/// How long after an answer of the upstream's is sent the next one of its
/// key goes: it lifts the limits other agents met on that key, which hold
/// back the queued agents that would meet them, so one a minute lifts them
/// soon enough.
const ANSWER_RESENT_AFTER: std::time::Duration = std::time::Duration::from_secs(60);

/// How long after a subagent's request is sent the next one goes: the
/// daemon counts a subagent whose stop was lost until none has passed for
/// far longer.
const SUBAGENT_REQUEST_RESENT_AFTER: std::time::Duration = std::time::Duration::from_secs(60);

impl Reporter {
    pub(super) async fn run(
        mut self,
        mut events: tokio::sync::mpsc::UnboundedReceiver<shoal_proxy::Event>,
    ) {
        use shoal_proxy::Event;
        while let Some(event) = events.recv().await {
            match event {
                Event::Retrying {
                    failure,
                    attempt,
                    wait,
                    requested,
                } => {
                    self.limited(failure, Waits::default(), requested).await;
                    self.retrying(turn_failure(failure), attempt, wait).await;
                }
                // The reset goes first, so the turn's retry waits past it.
                // A subagent's failed stream ends no turn of the agent's own.
                Event::Failed {
                    failure,
                    in_stream,
                    wait,
                    retry_after,
                    subagent,
                    requested,
                } => {
                    self.retry_done().await;
                    if let Some(wait) = wait {
                        self.reset(self.after(wait)).await;
                    }
                    let waits = Waits { wait, retry_after };
                    self.limited(failure, waits, requested).await;
                    if in_stream && self.ends_turns && !subagent {
                        self.turn_failed(turn_failure(failure)).await;
                    }
                }
                // An upstream that answers refuses nothing until.
                Event::Answered(requested) => self.answered(requested).await,
                Event::SubagentRequest => self.subagent_request().await,
                Event::Refused { request, requested } => {
                    self.keep_refused(*request, requested).await;
                }
            }
        }
    }

    /// Show the retry the proxy waits `wait` to make in the agent's status.
    async fn retrying(
        &mut self,
        failure: crate::state::TurnFailure,
        attempt: u32,
        wait: std::time::Duration,
    ) {
        let retry = shoal_protocol::executions::ProxyRetry {
            failure,
            attempt,
            next_at: self.after(wait),
        };
        self.sent.retry |= self.retried(Some(retry)).await;
    }

    /// Clear what the daemon holds of an outage the upstream's answer ended,
    /// each report on its own, and tell it the upstream answers. A clear the
    /// daemon did not take stays in [`Sent`], so the next event's reports go
    /// out as they should.
    async fn answered(&mut self, requested: shoal_proxy::Requested) {
        self.retry_done().await;
        if self.sent.reset.is_some() && self.reset_cleared().await {
            self.sent.reset = None;
        }
        self.answer(self.key(requested.model)).await;
    }

    /// Tell the daemon the upstream answered a request of `key`, which
    /// lifts the limits of that key, this proxy's among them: at once while
    /// it shows a limit of this one's, and otherwise once
    /// [`ANSWER_RESENT_AFTER`] has passed since the last of the key.
    async fn answer(&mut self, key: LimitKey) {
        let now = (self.now)();
        let recent = (self.sent.answered.get(&key))
            .is_some_and(|sent| now.duration_since(*sent) < ANSWER_RESENT_AFTER);
        if !self.sent.limits.contains_key(&key) && recent {
            return;
        }
        let report = crate::protocol::AgentMethod::ReportUpstreamAnswered {
            workspace: SpaceSelector::id(&self.workspace),
            execution: self.execution.clone(),
            key: key.clone(),
        };
        if self.send(report).await {
            self.sent.limits.remove(&key);
            self.sent.answered.insert(key, now);
        }
    }

    /// Keep `request`, which a limit of the proxy's own key refused for
    /// what `requested` names, for the daemon to send again while the limit
    /// holds the agents of its key. A proxy that sends each agent's own
    /// login keeps none, since the daemon cannot send it. A request it
    /// fails to keep only goes unprobed.
    async fn keep_refused(
        &self,
        request: shoal_proxy::StoredRequest,
        requested: shoal_proxy::Requested,
    ) {
        if self.account.is_none() {
            return;
        }
        let key = self.key(requested.model);
        let (dir, execution) = (self.refused_requests.clone(), self.execution.clone());
        let _ = tokio::task::spawn_blocking(move || {
            shoal_core::proxy::refused::keep(&dir, &execution, &key, &request)
        })
        .await;
    }

    /// Tell the daemon the upstream is under the limit `failure` says, if
    /// any, for what `requested` names, lifting at the end `waits` names
    /// when the upstream said when. The same limit goes again only once
    /// [`LIMIT_RESENT_AFTER`] has passed.
    async fn limited(
        &mut self,
        failure: shoal_proxy::Failure,
        waits: Waits,
        requested: shoal_proxy::Requested,
    ) {
        let Some(limit) = service_limit(failure) else {
            return;
        };
        let now = (self.now)();
        let limit = UpstreamLimit {
            limit,
            until: waits.wait.map(|wait| now + wait),
            retry_at: waits.retry_after.map(|wait| now + wait),
            key: self.key(requested.model),
            api: requested.api.map(upstream_api),
        };
        let recent = (self.sent.limits.get(&limit.key)).is_some_and(|(sent, at)| {
            *sent == limit && now.duration_since(*at) < LIMIT_RESENT_AFTER
        });
        if !recent && self.limit_sent(Some(limit.clone())).await {
            self.sent.limits.insert(limit.key.clone(), (limit, now));
        }
    }

    /// The key of a request of this proxy's that named `model`.
    fn key(&self, model: Option<String>) -> LimitKey {
        LimitKey {
            account: self.account.clone(),
            model,
        }
    }

    /// Tell the daemon a subagent's request passed, unless one did less
    /// than [`SUBAGENT_REQUEST_RESENT_AFTER`] before.
    async fn subagent_request(&mut self) {
        let now = (self.now)();
        let recent = (self.sent.subagent_request)
            .is_some_and(|sent| now.duration_since(sent) < SUBAGENT_REQUEST_RESENT_AFTER);
        let report = crate::protocol::AgentMethod::ReportSubagentRequest {
            space: SpaceSelector::id(&self.workspace),
            execution: self.execution.clone(),
        };
        if !recent && self.send(report).await {
            self.sent.subagent_request = Some(now);
        }
    }

    /// Whether the daemon took the upstream's `limit`.
    async fn limit_sent(&self, limit: Option<UpstreamLimit>) -> bool {
        self.send(crate::protocol::AgentMethod::ReportUpstreamLimit {
            workspace: SpaceSelector::id(&self.workspace),
            execution: self.execution.clone(),
            limit,
        })
        .await
    }

    /// Whether the daemon took the clearing of the upstream's reset.
    async fn reset_cleared(&self) -> bool {
        self.send(crate::protocol::AgentMethod::ReportUpstreamReset {
            workspace: SpaceSelector::id(&self.workspace),
            execution: self.execution.clone(),
            resets_at: None,
        })
        .await
    }

    /// Take the retry the agent's status shows away, when it shows one.
    async fn retry_done(&mut self) {
        if self.sent.retry && self.retried(None).await {
            self.sent.retry = false;
        }
    }

    async fn retried(&self, retry: Option<shoal_protocol::executions::ProxyRetry>) -> bool {
        self.send(crate::protocol::AgentMethod::ReportProxyRetry {
            workspace: SpaceSelector::id(&self.workspace),
            execution: self.execution.clone(),
            retry,
        })
        .await
    }

    fn after(&self, wait: std::time::Duration) -> UnixTime {
        (self.now)() + wait
    }

    /// Tell the daemon the upstream refuses requests until `resets_at`, so a retry of the agent's turn, which the agent itself
    /// may report, waits past it. The same reset, a second off for the time
    /// it took to arrive, is not sent again.
    async fn reset(&mut self, resets_at: UnixTime) {
        if self
            .sent
            .reset
            .is_some_and(|sent| sent.abs_diff(resets_at) <= std::time::Duration::from_secs(1))
        {
            return;
        }
        let delivered = self
            .send(crate::protocol::AgentMethod::ReportUpstreamReset {
                workspace: SpaceSelector::id(&self.workspace),
                execution: self.execution.clone(),
                resets_at: Some(resets_at),
            })
            .await;
        if delivered {
            self.sent.reset = Some(resets_at);
        }
    }

    async fn turn_failed(&self, failure: crate::state::TurnFailure) {
        self.send(crate::protocol::AgentMethod::ReportTurnFailure {
            workspace: SpaceSelector::id(&self.workspace),
            failure,
            resets_at: None,
            session: None,
            execution: Some(self.execution.clone()),
            turn_end: Default::default(),
            made: None,
        })
        .await;
    }

    /// The wrapper writes nothing, since its terminal is the agent's: a
    /// report that fails leaves the retry or turn to the user. One an
    /// upgraded daemon refuses for its protocol goes through the installed
    /// release instead.
    async fn send(&self, report: crate::protocol::AgentMethod) -> bool {
        send_report(&self.paths, report).await
    }
}

/// The turn failure a proxy failure is.
fn turn_failure(failure: shoal_proxy::Failure) -> crate::state::TurnFailure {
    use crate::state::TurnFailure;
    use shoal_proxy::Failure;
    match failure {
        Failure::RateLimited => TurnFailure::RateLimited,
        Failure::Overloaded | Failure::Unreachable => TurnFailure::Overloaded,
        Failure::ServerError => TurnFailure::ServerError,
        Failure::Exhausted | Failure::Other => TurnFailure::Other,
    }
}

/// The API a request the proxy read speaks.
fn upstream_api(protocol: shoal_proxy::Protocol) -> UpstreamApi {
    match protocol {
        shoal_proxy::Protocol::AnthropicMessages => UpstreamApi::AnthropicMessages,
        shoal_proxy::Protocol::OpenAiResponses => UpstreamApi::OpenAiResponses,
    }
}

/// The limit of its upstream a proxy failure shows, if any.
fn service_limit(
    failure: shoal_proxy::Failure,
) -> Option<shoal_protocol::executions::ServiceLimit> {
    use shoal_protocol::executions::ServiceLimit;
    use shoal_proxy::Failure;
    match failure {
        Failure::RateLimited => Some(ServiceLimit::RateLimited),
        Failure::Exhausted => Some(ServiceLimit::Exhausted),
        Failure::Overloaded | Failure::ServerError | Failure::Unreachable | Failure::Other => None,
    }
}

/// Start a proxy that forwards to `upstream` on a free loopback port,
/// serving on this process's runtime, sending the upstream `key`, the value
/// of the proxy's own.
pub(crate) async fn start(upstream_url: &str, key: Option<&str>) -> Result<Running> {
    let mut upstream = shoal_proxy::Upstream::parse(upstream_url)?;
    if let Some(key) = key {
        upstream = upstream.with_key(key)?;
    }
    // Only an `upstream` takes a key, so a keyed proxy forwards to its own.
    let account = key.map(|key| UpstreamAccount {
        upstream: upstream_url.to_owned(),
        account: shoal_core::accounts::fingerprint(key),
    });
    let (sender, events) = tokio::sync::mpsc::unbounded_channel();
    let key = uuid::Uuid::new_v4().simple().to_string();
    let proxy = shoal_proxy::Proxy::bind(upstream, &key, sender)
        .await
        .context("start the agent's proxy")?;
    let url = format!("http://{}", proxy.local_addr()?);
    let private = tempfile::Builder::new()
        .prefix("shoal-proxy-")
        .tempdir()
        .context("make the proxy's private directory")?;
    Ok(Running {
        url,
        upstream: upstream_url.to_owned(),
        key,
        account,
        private,
        serving: tokio::spawn(proxy.serve()),
        events: Some(events),
        reporting: None,
    })
}

#[cfg(test)]
mod tests;
