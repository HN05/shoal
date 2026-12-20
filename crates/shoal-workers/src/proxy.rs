use anyhow::Context;
use anyhow::Result;
use shoal_core::paths::StateFiles as _;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::executions::{LimitKey, UpstreamAccount, UpstreamApi, UpstreamLimit};
use shoal_protocol::{space_names::SpaceSelector, time::UnixTime};
use std::collections::HashMap;

use crate::{client::connection::CommandPaths, wrapper_requests::send_report};

pub(crate) struct Running {
    pub(crate) url: String,
    /// A restore compares it with where its command's would go.
    pub(crate) upstream: String,
    /// The proxy answers only requests that name it.
    pub(crate) key: String,
    /// Sent in place of the agent's own login; its upstream limits belong to
    /// it.
    account: Option<UpstreamAccount>,
    pub(crate) usage_account: Option<shoal_protocol::usage::Account>,
    /// Holds what the agent's launch must keep off its command line.
    private: tempfile::TempDir,
    serving: tokio::task::JoinHandle<std::io::Result<()>>,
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
    pub(crate) fn private_dir(&self) -> &std::path::Path {
        self.private.path()
    }

    /// When `ends_turns`, a failure it gave up on inside a response stream ends
    /// the turn, which the daemon may retry. Only an agent that reports no
    /// failed turn itself takes such a failure as its turn's end, since a
    /// subagent's request may fail while the turn goes on.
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

/// Returns whether the daemon took each. A report that fails leaves them to the
/// execution's end.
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

pub(super) struct Reporter {
    pub(super) paths: CommandPaths,
    pub(super) workspace: SpaceId,
    pub(super) execution: ExecutionId,
    pub(super) ends_turns: bool,
    pub(super) account: Option<UpstreamAccount>,
    pub(super) refused_requests: std::path::PathBuf,
    /// Kept so nothing is cleared that was never shown and the same reset is
    /// not sent again; a report the daemon did not take goes again with the
    /// next event.
    pub(super) sent: Sent,
    /// Reset and retry times count from it.
    pub(super) now: fn() -> UnixTime,
}

/// What the upstream said of how long it refuses requests: the latest end
/// it named, and its `Retry-After` alone.
#[derive(Default)]
struct Waits {
    wait: Option<std::time::Duration>,
    retry_after: Option<std::time::Duration>,
}

#[derive(Default)]
pub(super) struct Sent {
    retry: bool,
    reset: Option<UnixTime>,
    limits: HashMap<LimitKey, (UpstreamLimit, UnixTime)>,
    answered: HashMap<LimitKey, UnixTime>,
    subagent_request: Option<UnixTime>,
}

/// The daemon then counts a limit without a named end from when it was last
/// met, and learns again one it lost in a restart.
const LIMIT_RESENT_AFTER: std::time::Duration = std::time::Duration::from_secs(60);

/// An answer lifts the limits other agents met on its key, which hold back the
/// queued agents that would meet them, so one a minute lifts them soon enough.
const ANSWER_RESENT_AFTER: std::time::Duration = std::time::Duration::from_secs(60);

/// The daemon counts a subagent whose stop was lost until none has passed for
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

    /// A clear the daemon did not take stays in [`Sent`], so the next event's
    /// reports go out as they should.
    async fn answered(&mut self, requested: shoal_proxy::Requested) {
        self.retry_done().await;
        if self.sent.reset.is_some() && self.reset_cleared().await {
            self.sent.reset = None;
        }
        self.answer(self.key(requested.model)).await;
    }

    /// Lifts the limits of that key, this proxy's among them: at once while it
    /// shows a limit of this one's, and otherwise once [`ANSWER_RESENT_AFTER`]
    /// has passed since the last of the key.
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

    /// The daemon sends it again while the limit holds the agents of its key. A
    /// proxy that sends each agent's own login keeps none, since the daemon
    /// cannot send it. A request it fails to keep only goes unprobed.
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

    /// Lifts at the end `waits` names when the upstream said when. The same
    /// limit goes again only once [`LIMIT_RESENT_AFTER`] has passed.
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

    fn key(&self, model: Option<String>) -> LimitKey {
        LimitKey {
            account: self.account.clone(),
            model,
        }
    }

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

    async fn limit_sent(&self, limit: Option<UpstreamLimit>) -> bool {
        self.send(crate::protocol::AgentMethod::ReportUpstreamLimit {
            workspace: SpaceSelector::id(&self.workspace),
            execution: self.execution.clone(),
            limit,
        })
        .await
    }

    async fn reset_cleared(&self) -> bool {
        self.send(crate::protocol::AgentMethod::ReportUpstreamReset {
            workspace: SpaceSelector::id(&self.workspace),
            execution: self.execution.clone(),
            resets_at: None,
        })
        .await
    }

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

    /// Sent so a retry of the agent's turn, which the agent itself may report,
    /// waits past the reset. The same reset, a second off for the time it took
    /// to arrive, is not sent again.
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

fn upstream_api(protocol: shoal_proxy::Protocol) -> UpstreamApi {
    match protocol {
        shoal_proxy::Protocol::AnthropicMessages => UpstreamApi::AnthropicMessages,
        shoal_proxy::Protocol::OpenAiResponses => UpstreamApi::OpenAiResponses,
    }
}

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
    let usage_account = key.and_then(|key| {
        shoal_protocol::usage::Account::new(shoal_protocol::usage::Login::Gateway, key)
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
        usage_account,
        account,
        private,
        serving: tokio::spawn(proxy.serve()),
        events: Some(events),
        reporting: None,
    })
}

#[cfg(test)]
mod tests;
