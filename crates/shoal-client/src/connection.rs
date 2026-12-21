//! The connection to the daemon: one request per connection, sent with the
//! caller's scope token, and its reply.
use shoal_protocol::approvals::OutsideReach;
use shoal_protocol::connection::{AwaitedRestart, ProtocolMismatch};
use std::{
    io,
    sync::{
        OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use anyhow::{Context, Result, ensure};
use serde::de::DeserializeOwned;
use tokio::io::{AsyncBufRead, AsyncWrite, BufReader};

use crate::clock::{Instant, sleep, timeout};

use shoal_protocol::{
    devices::GatewayPass,
    paths::Paths,
    processes::Identity,
    protocol::{
        self, Body, DaemonMethod, DaemonStatus, ErrorCode, Method, Operation, Request, ViewPiece,
        timing,
    },
    scope_tokens::ScopeToken,
};

#[cfg(not(target_arch = "wasm32"))]
mod exit;
#[cfg(not(target_arch = "wasm32"))]
mod local;
#[cfg(not(target_arch = "wasm32"))]
mod split;
mod stream;

#[cfg(not(target_arch = "wasm32"))]
pub use exit::{ExitAnswer, Exiting, exit};
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use local::connect_socket;
#[cfg(not(target_arch = "wasm32"))]
pub use local::{CommandPaths, Connector};
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use split::open_split;
pub(crate) use stream::connect;
pub use stream::{Endpoint, Stream};

pub trait Daemon: crate::platform::MaybeSync {
    fn listing_on(&self) -> Option<shoal_protocol::hub::Location> {
        None
    }
    fn endpoint(&self) -> Endpoint<'_>;
    /// The scope token requests carry. `None` sends them as the user.
    fn scope(&self) -> Option<ScopeToken>;
    /// Carry `token`, which an approval of what the command does granted
    /// it, in the requests from now on, where the daemon keeps grants.
    fn hold_grant(&self, _token: ScopeToken) {}
    /// What the requests present as the gateway's, none for every caller
    /// but the gateway.
    fn gateway(&self) -> Option<GatewayPass> {
        None
    }
}

#[cfg(test)]
impl Daemon for Paths {
    fn endpoint(&self) -> Endpoint<'_> {
        Endpoint::Socket(self)
    }

    fn scope(&self) -> Option<ScopeToken> {
        None
    }
}

/// What the `shoal` command adds to its connections: it tells a daemon that
/// stopped answering from one that is not running, and tells the user what
/// a request waits for. Apps connect without it.
pub trait Supervision: Send + Sync {
    fn owner(&self, paths: &Paths) -> Option<Identity>;
    fn waiting_for_update(&self);
    fn waiting_for_restart(&self);
    /// Ask, in `scope`, that this process's command reach `outside`'s
    /// spaces, outside its scope, under its permission, as the daemon of
    /// `paths` refused them, with the scope token the approvals grant for
    /// the command's later requests. Its error, such as an approval request
    /// that waits, is the refused request's.
    fn reach<'a>(
        &'a self,
        paths: &'a Paths,
        scope: Option<ScopeToken>,
        outside: &'a OutsideReach,
    ) -> Reaching<'a>;
}

pub type Reaching<'a> =
    std::pin::Pin<Box<dyn Future<Output = Result<Option<ScopeToken>>> + Send + 'a>>;

static SUPERVISION: OnceLock<&'static dyn Supervision> = OnceLock::new();

pub fn supervise(supervision: &'static dyn Supervision) {
    let _ = SUPERVISION.set(supervision);
}

/// A daemon owns the state directory but does not answer.
#[derive(Debug)]
pub struct Unresponsive {
    pub owner: Identity,
}

impl std::fmt::Display for Unresponsive {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "the daemon (PID {}) is running but not responding; restart it with `shoal daemon restart`",
            self.owner.pid
        )
    }
}

fn unresponsive(endpoint: Endpoint<'_>) -> Option<Unresponsive> {
    let owner = SUPERVISION.get()?.owner(endpoint.local()?)?;
    Some(Unresponsive { owner })
}

async fn scope_reaching(
    daemon: &impl Daemon,
    outside: &OutsideReach,
) -> Result<Option<ScopeToken>> {
    if let (Some(supervision), Some(paths)) = (SUPERVISION.get(), daemon.endpoint().local()) {
        let reaching = supervision.reach(paths, daemon.scope(), outside);
        if let Some(token) = reaching.await? {
            daemon.hold_grant(token);
        }
    }
    Ok(daemon.scope())
}

fn request_to(daemon: &impl Daemon, method: impl Into<Method>) -> Request {
    Request {
        scope: daemon.scope(),
        listing_on: daemon.listing_on(),
        gateway: daemon.gateway(),
        ..Request::new(method)
    }
}

/// The open stream and the daemon's first reply to `method`, which may be a
/// [`Body::Error`].
pub(crate) async fn open(
    daemon: &impl Daemon,
    method: impl Into<Method>,
) -> Result<(Stream, Body)> {
    let (reader, body) = open_buffered(daemon, method).await?;
    Ok((reader.into_inner(), body))
}

/// [`open`], keeping the frames the reader buffered after the first reply.
pub(crate) async fn open_buffered(
    daemon: &impl Daemon,
    method: impl Into<Method>,
) -> Result<(BufReader<Stream>, Body)> {
    let mut request = request_to(daemon, method);
    let mut waiting = DaemonWait::default();
    let mut asked = Vec::new();
    loop {
        let mut reached = None;
        let sent = async {
            let mut stream = connect(daemon.endpoint()).await?;
            reached = waiting.reached(daemon.endpoint());
            send(&mut stream, &request).await?;
            let mut stream = BufReader::new(stream);
            let body = reply(&mut stream, &request).await?;
            daemon.endpoint().heard(&body).await;
            Ok((stream, body))
        };
        match sent.await {
            Ok((stream, body)) => match waiting.held_back(daemon.endpoint(), &request, body) {
                Some(Body::OutsideReach(outside))
                    if !(outside.asking.iter()).all(|asking| asked.contains(asking)) =>
                {
                    // Refused before it acted, it goes again once reaching
                    // the spaces gave the command a new scope.
                    asked.extend(outside.asking.iter().cloned());
                    let scope = scope_reaching(daemon, &outside).await?;
                    if scope == request.scope {
                        return Ok((stream, answered(&request, Body::OutsideReach(outside))));
                    }
                    request.scope = scope;
                }
                Some(body) => return Ok((stream, answered(&request, body))),
                None => waiting.pause().await?,
            },
            Err(error) => {
                (waiting.retry(&request, error, reached)).await?;
            }
        }
    }
}

static ANSWERED_CHANGE: AtomicBool = AtomicBool::new(false);

/// `body`, recording that the daemon answered `request` when sending it
/// again would not leave the same state.
fn answered(request: &Request, body: Body) -> Body {
    if !request.method.repeatable() {
        ANSWERED_CHANGE.store(true, Ordering::Relaxed);
    }
    body
}

/// Whether the daemon answered a request of this process that sending again
/// would not repeat, so running the command again would not either.
pub fn answered_change() -> bool {
    ANSWERED_CHANGE.load(Ordering::Relaxed)
}

/// Why a request is sent again until a daemon takes it. A daemon whose
/// executable an update replaced refuses newer requests without running
/// them, then restarts with the update once idle, or once a hub rollout
/// switches its machine. A daemon about to exit holds back requests that
/// would start work. A daemon closes a connection whose request does not
/// arrive in time, and never runs a request it did not take whole.
#[derive(Default)]
struct DaemonWait {
    update: Option<UpdateWait>,
    exit_deadline: Option<Instant>,
    /// A daemon held the request back for its exit, so the next daemon may
    /// not listen yet.
    exiting: bool,
    held_by: Option<Identity>,
    unsent_resends: u32,
    /// The last connection the daemon closed before taking the request.
    unsent: Option<anyhow::Error>,
}

struct UpdateWait {
    awaited: AwaitedRestart,
    since: Instant,
}

impl DaemonWait {
    /// `body`, or `None` when a daemon about to exit held `request` back and
    /// it must be sent again. A daemon control takes the refusal as its answer.
    fn held_back(&mut self, endpoint: Endpoint<'_>, request: &Request, body: Body) -> Option<Body> {
        let held_back = matches!(
            &body,
            Body::Error {
                code: ErrorCode::Exiting,
                ..
            }
        );
        if !held_back || request.method.controls_daemon() {
            return Some(body);
        }
        // A later daemon may hold it back too, as across two restarts.
        let supervision = SUPERVISION.get();
        let paths = endpoint.local();
        self.held_by =
            (supervision.zip(paths)).and_then(|(supervision, paths)| supervision.owner(paths));
        if !self.exiting {
            self.exiting = true;
            if let Some(supervision) = supervision {
                supervision.waiting_for_restart();
            }
        }
        None
    }

    fn reached(&self, endpoint: Endpoint<'_>) -> Option<Identity> {
        let supervision = SUPERVISION.get().filter(|_| self.exiting)?;
        supervision.owner(endpoint.local()?)
    }

    /// Whether `error` falls in the gap before the next daemon: no socket, or
    /// a connection that the daemon which held the request back closed
    /// unanswered. Another daemon that closed it may have run the request,
    /// so that is no gap.
    fn gap(&self, error: &anyhow::Error, reached: Option<&Identity>) -> bool {
        let by_holder = reached.is_some() && reached == self.held_by.as_ref();
        self.exiting && (is_unreachable(error) || (by_holder && stream_closed(error)))
    }

    async fn retry(
        &mut self,
        request: &Request,
        error: anyhow::Error,
        reached: Option<Identity>,
    ) -> Result<()> {
        if self.gap(&error, reached.as_ref()) {
            return self.pause().await.map_err(|timeout| error.context(timeout));
        }
        if is_unsent(&error) && self.unsent_resends < UNSENT_RESENDS {
            self.unsent_resends += 1;
            self.unsent = Some(error);
            return Ok(());
        }
        let error = self.reported(error);
        let Some(awaited) = awaited_restart(&request.method, &error) else {
            return Err(error);
        };
        let since = self.awaiting(awaited);
        let limit = awaited.wait_limit();
        if Instant::now() >= since + limit {
            return Err(error.context(format!(
                "the daemon did not restart with the installed update within {} minutes",
                limit.as_secs() / 60
            )));
        }
        sleep(timing::UPDATE_POLL_INTERVAL).await;
        Ok(())
    }

    /// The error to report for a request that failed with `error`: once a
    /// request sent again finds no daemon, the connection the daemon closed
    /// before, which tells callers that it restarts.
    fn reported(&mut self, error: anyhow::Error) -> anyhow::Error {
        match self.unsent.take() {
            Some(unsent) if is_unreachable(&error) => unsent,
            _ => error,
        }
    }

    /// When the wait for the `awaited` restart began. A refusal that
    /// promises another restart, as when a rollout's switch leaves the daemon
    /// to drain its work, starts a new wait.
    fn awaiting(&mut self, awaited: AwaitedRestart) -> Instant {
        match &self.update {
            Some(wait) if wait.awaited == awaited => return wait.since,
            Some(_) => {}
            None => {
                if let Some(supervision) = SUPERVISION.get() {
                    supervision.waiting_for_update();
                }
            }
        }
        let since = Instant::now();
        self.update = Some(UpdateWait { awaited, since });
        since
    }

    async fn pause(&mut self) -> Result<()> {
        let deadline =
            *(self.exit_deadline).get_or_insert_with(|| Instant::now() + timing::EXIT_WAIT_TIMEOUT);
        ensure!(
            Instant::now() < deadline,
            "the daemon held the request back for its exit and no daemon took it within {} minutes",
            timing::EXIT_WAIT_TIMEOUT.as_secs() / 60
        );
        sleep(timing::UPDATE_POLL_INTERVAL).await;
        Ok(())
    }
}

/// The restart onto the installed update that `method` waits for, when
/// `error` is its refusal by an older daemon that promises one. Daemon
/// controls report the mismatch at once, so they can replace the daemon.
fn awaited_restart(method: &Method, error: &anyhow::Error) -> Option<AwaitedRestart> {
    if method.controls_daemon() {
        return None;
    }
    error.downcast_ref::<ProtocolMismatch>()?.awaits
}

async fn reply(stream: &mut (impl AsyncBufRead + Unpin), request: &Request) -> Result<Body> {
    let reply = protocol::read_response(stream).await?;
    if reply.protocol != protocol::VERSION {
        let (awaits, refusal) = match reply.body {
            Body::Error { code, message } => (AwaitedRestart::promised_by(&code), Some(message)),
            _ => (None, None),
        };
        return Err(ProtocolMismatch {
            daemon: reply.protocol,
            awaits,
            refusal,
        }
        .into());
    }
    ensure!(reply.id == request.id, "unexpected daemon response ID");
    Ok(reply.body)
}

/// One request. A daemon's error reply fails as `code: message`.
pub(crate) async fn call(daemon: &impl Daemon, method: impl Into<Method>) -> Result<Body> {
    let method = method.into();
    let duration = if method.controls_daemon() {
        timing::ADMIN_REQUEST_TIMEOUT
    } else {
        timing::REQUEST_TIMEOUT
    };
    let _span = shoal_protocol::profile::span("call", || method.name());
    let (_stream, body) = timeout(duration, open(daemon, method))
        .await
        .map_err(|_| {
            let error = anyhow::anyhow!("daemon request timed out");
            match unresponsive(daemon.endpoint()) {
                Some(unresponsive) => error.context(unresponsive),
                None => error,
            }
        })??;
    body.into_result()
}

/// A request built before it is sent, typed by its answer. A picker passes
/// one so that the daemon offers the spaces the request may act on.
pub struct Prepared<T> {
    operation: Operation,
    answer: std::marker::PhantomData<fn() -> T>,
}

impl<T> Prepared<T> {
    pub fn new(method: impl Into<Operation>) -> Self {
        Self {
            operation: method.into(),
            answer: std::marker::PhantomData,
        }
    }

    pub fn operation(&self) -> &Operation {
        &self.operation
    }
}

impl<T: TryFrom<Body, Error = anyhow::Error>> Prepared<T> {
    pub async fn send(self, daemon: &impl Daemon) -> Result<T> {
        request(daemon, self.operation).await
    }
}

pub struct PreparedPages<T> {
    operation: Operation,
    items: std::marker::PhantomData<fn() -> T>,
}

impl<T> PreparedPages<T> {
    pub fn new(method: impl Into<Operation>) -> Self {
        Self {
            operation: method.into(),
            items: std::marker::PhantomData,
        }
    }
}

impl<T> PreparedPages<T>
where
    Vec<T>: TryFrom<Body, Error = anyhow::Error>,
{
    pub async fn send(self, daemon: &impl Daemon) -> Result<Vec<T>> {
        pages(daemon, self.operation).await
    }
}

pub trait Sendable {
    fn into_operation(self) -> Operation;
}

impl<T> Sendable for Prepared<T> {
    fn into_operation(self) -> Operation {
        self.operation
    }
}

impl<T> Sendable for PreparedPages<T> {
    fn into_operation(self) -> Operation {
        self.operation
    }
}

pub(crate) async fn request<T>(daemon: &impl Daemon, method: impl Into<Method>) -> Result<T>
where
    T: TryFrom<Body, Error = anyhow::Error>,
{
    T::try_from(call(daemon, method).await?)
}

pub(crate) async fn pages<T>(daemon: &impl Daemon, method: impl Into<Method>) -> Result<Vec<T>>
where
    Vec<T>: TryFrom<Body, Error = anyhow::Error>,
{
    let method = method.into();
    let _span = shoal_protocol::profile::span("call", || method.name());
    let (mut reader, body) = open_buffered(daemon, method).await?;
    let mut items = Vec::<T>::try_from(body)?;
    loop {
        let response = protocol::read_response(&mut reader).await?;
        match response.body {
            Body::Ok => return Ok(items),
            body => items.extend(Vec::<T>::try_from(body)?),
        }
    }
}

pub(crate) async fn joined<T: DeserializeOwned>(
    daemon: &impl Daemon,
    method: impl Into<Method>,
    what: &str,
) -> Result<T> {
    let pieces = pages::<ViewPiece>(daemon, method).await?;
    let json: String = pieces.into_iter().map(|piece| piece.0).collect();
    serde_json::from_str(&json).with_context(|| format!("the daemon sent an invalid {what}"))
}

/// `None` when no daemon is running; one that runs without answering is an
/// [`Unresponsive`] error.
pub async fn status(daemon: &impl Daemon) -> Result<Option<DaemonStatus>> {
    match request(daemon, DaemonMethod::Status).await {
        Ok(status) => Ok(Some(status)),
        Err(error) if not_running(&error) => Ok(None),
        Err(error) => Err(error),
    }
}

/// No daemon listens on the socket or owns the state directory.
pub(crate) fn not_running(error: &anyhow::Error) -> bool {
    is_unreachable(error) && !error.is::<Unresponsive>()
}

/// No daemon listens on the socket, though one may own the state directory.
pub fn is_unreachable(error: &anyhow::Error) -> bool {
    error
        .chain()
        .filter_map(|e| e.downcast_ref::<io::Error>())
        .any(|e| {
            matches!(
                e.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
            )
        })
}

/// Most times a request goes again after the daemon closed its connection
/// before taking it.
const UNSENT_RESENDS: u32 = 3;

/// The write of a request failed, so the daemon did not take all of it.
#[derive(Debug)]
struct Unsent;

impl std::fmt::Display for Unsent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("send the request to the daemon")
    }
}

async fn send(writer: &mut (impl AsyncWrite + Unpin), request: &Request) -> Result<()> {
    protocol::write(writer, request).await.context(Unsent)
}

fn is_unsent(error: &anyhow::Error) -> bool {
    error.is::<Unsent>() && stream_closed(error)
}

/// The daemon closed the connection, as it does across a restart.
pub fn stream_closed(error: &anyhow::Error) -> bool {
    error
        .chain()
        .filter_map(|e| e.downcast_ref::<io::Error>())
        .any(|e| {
            matches!(
                e.kind(),
                io::ErrorKind::UnexpectedEof
                    | io::ErrorKind::ConnectionReset
                    | io::ErrorKind::BrokenPipe
            )
        })
}

/// Opens `method` again until a daemon answers. Use it only for read-only
/// followers: an ordinary request must never repeat an operation whose reply
/// was lost.
pub async fn reconnect<M: Into<Method>>(
    daemon: &impl Daemon,
    method: impl Fn() -> M,
) -> Result<(BufReader<Stream>, Body)> {
    timeout(timing::DAEMON_WAIT_TIMEOUT, async {
        loop {
            match open_buffered(daemon, method()).await {
                Ok(connection) => return Ok(connection),
                Err(error) if is_unreachable(&error) || stream_closed(&error) => {
                    sleep(timing::DAEMON_POLL_INTERVAL).await
                }
                Err(error) => return Err(error),
            }
        }
    })
    .await
    .context("daemon did not restart for the followed stream")?
}

/// The reply to a request that waits for an event, across daemon restarts.
/// Use it only for requests that are safe to repeat.
///
/// A closed connection asks again at once. An unreachable socket is retried
/// within the start budget, or the restart budget once the daemon went away.
/// After a restart, a scope refusal is retried too: a restarted daemon knows
/// an execution's scope only once its wrapper reattaches. `restarted` says
/// the daemon restarted before this wait began.
pub async fn await_reply<M: Into<Method>>(
    daemon: &impl Daemon,
    method: impl Fn() -> M,
    restarted: bool,
) -> Result<Body> {
    let mut outage = restarted.then(Outage::restart);
    loop {
        let reply = open(daemon, method()).await;
        match reply.and_then(|(_stream, body)| body.into_result()) {
            Ok(body) => return Ok(body),
            Err(error) if stream_closed(&error) => outage = Some(Outage::restart()),
            Err(error) if is_unreachable(&error) || (outage.is_some() && scope_denied(&error)) => {
                if outage.get_or_insert_with(Outage::start).over() {
                    return Err(error.context("daemon did not restart"));
                }
            }
            Err(error) => return Err(error),
        }
        sleep(timing::DAEMON_POLL_INTERVAL).await;
    }
}

/// The result of `ask`, requests that are safe to repeat, from a daemon that
/// restarted. Within the restart budget, a scope refusal and an unreachable
/// machine are retried with the connection failures: a restarted daemon
/// knows an execution's scope only once its wrapper reattaches, and the hub
/// cannot reach a machine while either restarts.
pub async fn after_restart<T, F>(ask: impl Fn() -> F) -> Result<T>
where
    F: Future<Output = Result<T>>,
{
    let deadline = Instant::now() + timing::DAEMON_RESTART_TIMEOUT;
    loop {
        match ask().await {
            Err(error)
                if Instant::now() < deadline
                    && (is_unreachable(&error)
                        || stream_closed(&error)
                        || scope_denied(&error)
                        || machine_unreachable(&error)) =>
            {
                sleep(timing::DAEMON_POLL_INTERVAL).await;
            }
            answer => return answer,
        }
    }
}

struct Outage {
    /// When the daemon last went away, or the socket was first found unreachable.
    since: Instant,
    limit: Duration,
}

impl Outage {
    fn restart() -> Self {
        Self {
            since: Instant::now(),
            limit: timing::DAEMON_RESTART_TIMEOUT,
        }
    }

    fn start() -> Self {
        Self {
            since: Instant::now(),
            limit: timing::DAEMON_WAIT_TIMEOUT,
        }
    }

    fn over(&self) -> bool {
        self.since.elapsed() >= self.limit
    }
}

pub fn scope_denied(error: &anyhow::Error) -> bool {
    error
        .downcast_ref::<protocol::RemoteError>()
        .is_some_and(|remote| remote.code == protocol::ErrorCode::ScopeDenied)
}

/// The device a request went through a gateway for is signed out: it was
/// revoked or removed, or signed out itself.
pub fn signed_out(error: &anyhow::Error) -> bool {
    error.is::<crate::gateway::SignedOut>()
        || (error.downcast_ref::<protocol::RemoteError>())
            .is_some_and(|remote| remote.code == protocol::ErrorCode::SignedOut)
}

/// The daemon answered that what the request names does not exist, or not
/// yet.
pub fn not_found(error: &anyhow::Error) -> bool {
    error
        .downcast_ref::<protocol::RemoteError>()
        .is_some_and(|remote| remote.code == protocol::ErrorCode::NotFound)
}

/// The daemon answered that the other machine a request goes to cannot be
/// reached now.
pub fn machine_unreachable(error: &anyhow::Error) -> bool {
    error
        .downcast_ref::<protocol::RemoteError>()
        .is_some_and(|remote| remote.code == protocol::ErrorCode::MachineUnreachable)
}

/// The daemon answered that the machine a start goes to is not connected,
/// so the start never reached it.
pub fn dropped_out(error: &anyhow::Error) -> bool {
    error
        .downcast_ref::<protocol::RemoteError>()
        .is_some_and(|remote| remote.code == protocol::ErrorCode::DroppedOut)
}

fn starting(error: &anyhow::Error) -> bool {
    error
        .downcast_ref::<protocol::RemoteError>()
        .is_some_and(|remote| remote.code == protocol::ErrorCode::Starting)
}

/// Wait for the daemon to be running (or stopped). A daemon that answers
/// with the startup step it runs is at work, so the limit counts only the
/// time since its last such answer.
pub async fn wait(daemon: &impl Daemon, running: bool) -> Result<()> {
    // A stopping daemon first stops its connected executions.
    let limit = if running {
        timing::DAEMON_WAIT_TIMEOUT
    } else {
        timing::DAEMON_WAIT_TIMEOUT + timing::WORKSPACE_STOP_TIMEOUT
    };
    let mut deadline = Instant::now() + limit;
    loop {
        let last_error = match status(daemon).await {
            Ok(status) if status.is_some() == running => return Ok(()),
            Ok(_) => None,
            Err(error) => Some(error),
        };
        if running && last_error.as_ref().is_some_and(starting) {
            deadline = Instant::now() + limit;
        }
        ensure!(
            Instant::now() < deadline,
            "daemon did not {} within {} seconds{}",
            if running { "start" } else { "stop" },
            limit.as_secs(),
            last_error.map(|e| format!(": {e:#}")).unwrap_or_default()
        );
        sleep(timing::DAEMON_POLL_INTERVAL).await;
    }
}

#[cfg(test)]
mod tests;
