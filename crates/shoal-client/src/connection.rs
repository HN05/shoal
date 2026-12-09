//! The connection to the daemon: one request per connection, sent with the
//! caller's scope token, and its reply.
use shoal_ids::space_ids::SpaceNumber;
use shoal_protocol::approvals::OutsideReach;
use shoal_protocol::connection::ProtocolMismatch;
use std::{
    io,
    ops::Deref,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use anyhow::{Context, Result, ensure};
use serde::de::DeserializeOwned;
use tokio::{
    io::{AsyncBufRead, BufReader},
    net::{
        UnixStream,
        unix::{OwnedReadHalf, OwnedWriteHalf},
    },
    time::{Instant, sleep, timeout},
};

use shoal_protocol::{
    paths::Paths,
    processes::Identity,
    protocol::{
        self, Body, DaemonMethod, DaemonStatus, ErrorCode, ExitRequest, ExitWhen, Method,
        Operation, Request, Response, ViewPiece, Work, timing,
    },
    scope_tokens::ScopeToken,
};

/// A daemon to send requests to, and the scope they carry.
pub trait Daemon: Sync {
    fn paths(&self) -> &Paths;
    /// The scope token requests carry. `None` sends them as the user.
    fn scope(&self) -> Option<ScopeToken>;
    /// Carry `token`, which an approval of what the command does granted
    /// it, in the requests from now on, where the daemon keeps grants.
    fn hold_grant(&self, _token: ScopeToken) {}
}

#[cfg(test)]
impl Daemon for Paths {
    fn paths(&self) -> &Paths {
        self
    }

    fn scope(&self) -> Option<ScopeToken> {
        None
    }
}

/// The daemon an app connects to, with the scope it chose.
#[derive(Debug, Clone)]
pub struct Connector {
    pub paths: Paths,
    pub scope: Option<ScopeToken>,
}

impl Connector {
    /// The daemon of `SHOAL_STATE_DIR` in `env`, the environment the app
    /// inherited, else of the default state directory under its `HOME`.
    pub fn new(env: &shoal_protocol::env::Environment) -> Result<Self> {
        let state = env.var_os(shoal_protocol::env::STATE_DIR).map(Into::into);
        Ok(Self {
            paths: Paths::new(env, state)?,
            scope: None,
        })
    }

    /// Requests as the agent of the workspace `token` belongs to.
    pub fn scope(self, token: ScopeToken) -> Self {
        Self {
            scope: Some(token),
            ..self
        }
    }
}

impl Daemon for Connector {
    fn paths(&self) -> &Paths {
        &self.paths
    }

    fn scope(&self) -> Option<ScopeToken> {
        self.scope.clone()
    }
}

/// The daemon of the `shoal` command, with the scope its requests carry.
/// Apps use [`Connector`] instead.
#[derive(Debug, Clone)]
pub struct CommandPaths {
    paths: Paths,
    /// The scope of the space the process acts for, which it inherited or
    /// acts in; `None` for the user.
    scope: Option<ScopeToken>,
    /// The scope an approval of what the command does granted it, which
    /// requests carry in place of `scope`. Clones share it: a grant that a
    /// request deep in the command obtains, such as one to reach a space
    /// outside the scope, covers the command's later requests.
    granted: Arc<Mutex<Option<ScopeToken>>>,
}

impl CommandPaths {
    /// The daemon of `paths`, reached in `scope`, the scope the process
    /// inherited.
    pub fn new(paths: Paths, scope: Option<ScopeToken>) -> Self {
        Self {
            paths,
            scope,
            granted: Arc::default(),
        }
    }

    /// Whether requests act for a space, whose permissions bound them,
    /// rather than for the user.
    pub fn is_scoped(&self) -> bool {
        self.scope.is_some()
    }

    /// Requests in the process's own scope, without the command's grant,
    /// which later grants to the command leave out too: an execution acts
    /// in its own right, and only the daemon that granted a scope token
    /// knows it.
    pub fn in_own_right(&self) -> Self {
        Self::new(self.paths.clone(), self.scope.clone())
    }

    /// Requests in the scope of `token`, that of the space whose agent the
    /// process runs, which no grant of the command so far covers.
    pub fn in_space_scope(&self, token: ScopeToken) -> Self {
        Self::new(self.paths.clone(), Some(token))
    }

    fn granted(&self) -> std::sync::MutexGuard<'_, Option<ScopeToken>> {
        (self.granted.lock()).unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl From<CommandPaths> for Paths {
    fn from(paths: CommandPaths) -> Self {
        paths.paths
    }
}

impl Deref for CommandPaths {
    type Target = Paths;

    fn deref(&self) -> &Paths {
        &self.paths
    }
}

impl Daemon for CommandPaths {
    fn paths(&self) -> &Paths {
        &self.paths
    }

    fn scope(&self) -> Option<ScopeToken> {
        (self.granted().clone()).or_else(|| self.scope.clone())
    }

    fn hold_grant(&self, token: ScopeToken) {
        *self.granted() = Some(token);
    }
}

/// What the `shoal` command adds to its connections: it tells a daemon that
/// stopped answering from one that is not running, and tells the user what
/// a request waits for. Apps connect without it.
pub trait Supervision: Send + Sync {
    /// The daemon that owns the state directory of `paths`, when one does.
    fn owner(&self, paths: &Paths) -> Option<Identity>;
    /// Tell the user a request waits for the daemon's restart with an
    /// installed update.
    fn waiting_for_update(&self);
    /// Tell the user a daemon about to exit held a request back until the
    /// next one answers.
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

/// What [`Supervision::reach`] does: the scope token an approval granted.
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

fn unresponsive(paths: &Paths) -> Option<Unresponsive> {
    let owner = SUPERVISION.get()?.owner(paths)?;
    Some(Unresponsive { owner })
}

/// The scope `daemon`'s requests carry once this process's command asked to
/// reach the spaces `outside` names, as its supervision does; unchanged
/// without one.
async fn scope_reaching(
    daemon: &impl Daemon,
    outside: &OutsideReach,
) -> Result<Option<ScopeToken>> {
    if let Some(supervision) = SUPERVISION.get() {
        let reaching = supervision.reach(daemon.paths(), daemon.scope(), outside);
        if let Some(token) = reaching.await? {
            daemon.hold_grant(token);
        }
    }
    Ok(daemon.scope())
}

fn request_to(daemon: &impl Daemon, method: impl Into<Method>) -> Request {
    Request {
        scope: daemon.scope(),
        ..Request::new(method)
    }
}

/// The open stream and the daemon's first reply to `method`, which may be a
/// [`Body::Error`].
pub(crate) async fn open(
    daemon: &impl Daemon,
    method: impl Into<Method>,
) -> Result<(UnixStream, Body)> {
    let (reader, body) = open_buffered(daemon, method).await?;
    Ok((reader.into_inner(), body))
}

/// [`open`], keeping the frames the reader buffered after the first reply.
pub(crate) async fn open_buffered(
    daemon: &impl Daemon,
    method: impl Into<Method>,
) -> Result<(BufReader<UnixStream>, Body)> {
    let mut request = request_to(daemon, method);
    let mut waiting = DaemonWait::default();
    let mut asked = Vec::new();
    loop {
        let mut reached = None;
        let sent = async {
            let mut stream = connect(daemon.paths()).await?;
            reached = waiting.reached(daemon.paths());
            protocol::write(&mut stream, &request).await?;
            let mut stream = BufReader::new(stream);
            let body = reply(&mut stream, &request).await?;
            Ok((stream, body))
        };
        match sent.await {
            Ok((stream, body)) => match waiting.held_back(daemon.paths(), &request, body) {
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

/// [`open_buffered`] with the stream split, so a task can own the receive
/// half. `limit` bounds the daemon's silence before each frame of its reply.
pub(crate) async fn open_split(
    daemon: &impl Daemon,
    method: impl Into<Method>,
    limit: Duration,
) -> Result<(BufReader<OwnedReadHalf>, OwnedWriteHalf, Body)> {
    let request = request_to(daemon, method);
    let mut waiting = DaemonWait::default();
    loop {
        let mut reached = None;
        let sent = async {
            let (reader, mut writer) = connect(daemon.paths()).await?.into_split();
            reached = waiting.reached(daemon.paths());
            protocol::write(&mut writer, &request).await?;
            let mut reader = BufReader::new(reader);
            let body = reply_kept_alive(&mut reader, &request, limit).await?;
            Ok((reader, writer, body))
        };
        // Only a reply, not the daemon's silence, is a refusal to retry.
        let sent: Result<_> = match sent.await {
            Ok((reader, writer, Ok(body))) => Ok((reader, writer, body)),
            Ok((_, _, Err(error))) => Err(error),
            Err(error) if waiting.gap(&error, reached.as_ref()) => Err(error),
            Err(error) => return Err(error),
        };
        match sent {
            Ok((reader, writer, body)) => match waiting.held_back(daemon.paths(), &request, body) {
                Some(body) => return Ok((reader, writer, answered(&request, body))),
                None => waiting.pause().await?,
            },
            Err(error) => {
                (waiting.retry(&request, error, reached)).await?;
            }
        }
    }
}

/// The daemon's reply to `request` after the keepalives it sends while it
/// still prepares it, failing once it sends nothing for `limit`.
async fn reply_kept_alive(
    stream: &mut (impl AsyncBufRead + Unpin),
    request: &Request,
    limit: Duration,
) -> Result<Result<Body>> {
    loop {
        let replied = timeout(limit, reply(stream, request))
            .await
            .with_context(|| format!("the daemon sent nothing for {} seconds", limit.as_secs()))?;
        if !matches!(replied, Ok(Body::Keepalive)) {
            return Ok(replied);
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
/// executable an update replaced refuses newer requests as updating without
/// running them, then restarts with the update once idle. A daemon about to
/// exit holds back requests that would start work.
#[derive(Default)]
struct DaemonWait {
    deadline: Option<Instant>,
    /// A daemon held the request back for its exit, so the next daemon may
    /// not listen yet.
    exiting: bool,
    /// The daemon that held it back, when supervision tells.
    held_by: Option<Identity>,
}

impl DaemonWait {
    /// `body`, or `None` when a daemon about to exit held `request` back and
    /// it must be sent again. A daemon control takes the refusal as its answer.
    fn held_back(&mut self, paths: &Paths, request: &Request, body: Body) -> Option<Body> {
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
        self.held_by = supervision.and_then(|supervision| supervision.owner(paths));
        if !self.exiting {
            self.exiting = true;
            if let Some(supervision) = supervision {
                supervision.waiting_for_restart();
            }
        }
        None
    }

    /// The daemon an attempt connected to, once one held the request back.
    fn reached(&self, paths: &Paths) -> Option<Identity> {
        let supervision = SUPERVISION.get().filter(|_| self.exiting)?;
        supervision.owner(paths)
    }

    /// Whether `error` falls in the gap before the next daemon: no socket, or
    /// a connection that the daemon which held the request back closed
    /// unanswered. Another daemon that closed it may have run the request,
    /// so that is no gap.
    fn gap(&self, error: &anyhow::Error, reached: Option<&Identity>) -> bool {
        let by_holder = reached.is_some() && reached == self.held_by.as_ref();
        self.exiting && (is_unreachable(error) || (by_holder && stream_closed(error)))
    }

    /// Returns after a pause to send `request` again, or fails with `error`.
    async fn retry(
        &mut self,
        request: &Request,
        error: anyhow::Error,
        reached: Option<Identity>,
    ) -> Result<()> {
        if self.gap(&error, reached.as_ref()) {
            return self.pause().await.map_err(|timeout| error.context(timeout));
        }
        if !awaits_update(&request.method, &error) {
            return Err(error);
        }
        let deadline = *self.deadline.get_or_insert_with(|| {
            if let Some(supervision) = SUPERVISION.get() {
                supervision.waiting_for_update();
            }
            Instant::now() + timing::UPDATE_WAIT_TIMEOUT
        });
        if Instant::now() >= deadline {
            return Err(error.context(format!(
                "the daemon did not restart with the installed update within {} minutes",
                timing::UPDATE_WAIT_TIMEOUT.as_secs() / 60
            )));
        }
        sleep(timing::UPDATE_POLL_INTERVAL).await;
        Ok(())
    }

    async fn pause(&mut self) -> Result<()> {
        let deadline =
            *(self.deadline).get_or_insert_with(|| Instant::now() + timing::EXIT_WAIT_TIMEOUT);
        ensure!(
            Instant::now() < deadline,
            "the daemon held the request back for its exit and no daemon took it within {} minutes",
            timing::EXIT_WAIT_TIMEOUT.as_secs() / 60
        );
        sleep(timing::UPDATE_POLL_INTERVAL).await;
        Ok(())
    }
}

/// Whether `error` is the refusal of `method` by an older daemon that
/// restarts onto the installed update. Daemon controls report the mismatch
/// at once, so they can replace the daemon.
fn awaits_update(method: &Method, error: &anyhow::Error) -> bool {
    error
        .downcast_ref::<ProtocolMismatch>()
        .is_some_and(|mismatch| mismatch.updating)
        && !method.controls_daemon()
}

async fn connect(paths: &Paths) -> Result<UnixStream> {
    UnixStream::connect(&paths.socket)
        .await
        .map_err(|error| match unresponsive(paths) {
            Some(unresponsive) => anyhow::Error::new(error).context(unresponsive),
            None => anyhow::Error::new(error).context(format!(
                "connect to {}; run `shoal daemon install` or `shoal daemon start`",
                paths.socket.display()
            )),
        })
}

async fn reply(stream: &mut (impl AsyncBufRead + Unpin), request: &Request) -> Result<Body> {
    let reply = protocol::read_response(stream).await?;
    if reply.protocol != protocol::VERSION {
        let updating = matches!(
            &reply.body,
            Body::Error {
                code: ErrorCode::Updating,
                ..
            }
        );
        return Err(ProtocolMismatch {
            daemon: reply.protocol,
            updating,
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
            match unresponsive(daemon.paths()) {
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

/// [`Prepared`] for a request answered in pages of `T`.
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

/// Either kind of prepared request.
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

/// The items of every page the daemon sends for `method` before `ok`.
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

/// The `what` the daemon sends for `method` as pieces of its JSON, joined.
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

/// Ask a running daemon to reread the global config; `false` when none is
/// running, since a starting daemon reads it anyway.
pub async fn reload_config(daemon: &impl Daemon) -> Result<bool> {
    match call(daemon, DaemonMethod::ReloadConfig).await {
        Ok(_) => Ok(true),
        Err(error) if not_running(&error) => Ok(false),
        Err(error) => Err(error),
    }
}

/// Asks the daemon to exit as `request` says, whatever its release. While
/// the daemon waits for work its exit would cut off, `waiting` hears that
/// work each time it changes.
pub async fn exit(
    daemon: &impl Daemon,
    request: ExitRequest,
    mut waiting: impl FnMut(&[Work]),
) -> Result<ExitAnswer> {
    let when = request.when;
    let request = request_to(daemon, request);
    let asked = async {
        let stream = UnixStream::connect(&daemon.paths().socket).await.ok()?;
        let mut stream = BufReader::new(stream);
        protocol::write(stream.get_mut(), &request).await.ok()?;
        let response = protocol::read::<Response>(&mut stream).await.ok()?;
        Some((response, stream))
    };
    // The answer reads the same in every protocol version. A daemon of a
    // release before MessagePack reads no request of this one, so it leaves
    // the exit unanswered.
    let Ok(Some((response, mut stream))) = timeout(timing::ADMIN_REQUEST_TIMEOUT, asked).await
    else {
        return Ok(ExitAnswer::Unanswered);
    };
    let mut waited_for = Vec::<Work>::new();
    let mut body = answered(&request, response.body);
    loop {
        match body {
            Body::Ok => return Ok(ExitAnswer::Exiting(Exiting { stream, waited_for })),
            Body::ExitWaits(work) if when == ExitWhen::IfIdle && Work::refuses_idle_exit(&work) => {
                return Ok(ExitAnswer::Refused(work));
            }
            Body::ExitWaits(work) => {
                waiting(&work);
                Work::list_new(&mut waited_for, work);
            }
            Body::Error {
                code: ErrorCode::InvalidRequest | ErrorCode::ProtocolMismatch | ErrorCode::Updating,
                ..
            } => return Ok(ExitAnswer::Unanswered),
            body => return body.into_result().map(|_| ExitAnswer::Unanswered),
        }
        // The work waited for may take long, and the daemon may go meanwhile,
        // as for an update or another exit.
        body = match protocol::read::<Response>(&mut stream).await {
            Ok(response) => response.body,
            Err(_) => return Ok(ExitAnswer::Gone(waited_for)),
        };
    }
}

/// How the daemon answered a request to exit.
pub enum ExitAnswer {
    /// It agreed to exit.
    Exiting(Exiting),
    /// It runs the work, which its exit would cut off, and stays.
    Refused(Vec<Work>),
    /// It went while it waited for the work, which a daemon that follows
    /// may still run.
    Gone(Vec<Work>),
    /// No daemon answered the request, as when none runs, it is still
    /// starting, or its release predates the request.
    Unanswered,
}

/// A daemon that agreed to exit, on the connection that hears what it left.
pub struct Exiting {
    stream: BufReader<UnixStream>,
    /// The work it waited for before it agreed, each once.
    pub waited_for: Vec<Work>,
}

impl Exiting {
    /// The spaces whose work the exit stopped and left for `shoal resume`,
    /// once its work has ended; `None` when the daemon does not say which.
    pub async fn stopped_spaces(mut self) -> Option<Vec<SpaceNumber>> {
        let limit = timing::DAEMON_WAIT_TIMEOUT + timing::WORKSPACE_STOP_TIMEOUT;
        let read = protocol::read::<Response>(&mut self.stream);
        match timeout(limit, read).await {
            Ok(Ok(Response {
                body: Body::Exited(exited),
                ..
            })) => exited.stopped_spaces(),
            _ => None,
        }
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
) -> Result<(BufReader<UnixStream>, Body)> {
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

/// A wait's time without a daemon to answer it.
struct Outage {
    /// When the daemon last went away, or the socket was first found unreachable.
    since: Instant,
    limit: Duration,
}

impl Outage {
    /// A daemon that answered before gets time to restart and reattach wrappers.
    fn restart() -> Self {
        Self {
            since: Instant::now(),
            limit: timing::DAEMON_RESTART_TIMEOUT,
        }
    }

    /// A daemon not reached yet gets the normal time to start.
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

/// The daemon answered that it is still starting.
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
