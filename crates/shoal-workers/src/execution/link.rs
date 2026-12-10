//! The wrapper's daemon connection. A reader task owns the receive half, so
//! waiting for a control is cancel-safe and adjacent frames are never lost.
use anyhow::{Result, anyhow, bail};
use backon::ExponentialBuilder;
use tokio::{
    io::BufReader,
    net::unix::{OwnedReadHalf, OwnedWriteHalf},
    sync::{mpsc, watch},
    task::JoinHandle,
    time::{Duration, Instant},
};

use shoal_ids::space_ids::SpaceNumber;

use super::program_status::Reporter;
use crate::{
    client::{
        connection::CommandPaths,
        executions::{self, Reattached},
    },
    model::Protection,
    paths::Paths,
    process::identity::Identity,
    protocol::{self, Body, Control, ExecutionEvent, ExecutionMethod, Reattach, timing},
};

pub(super) struct Link {
    connection: Connection,
    reattach: Option<Reattachment>,
    aside: Aside,
    /// The space's number, once the daemon renumbered it.
    renumbered: Option<SpaceNumber>,
}

/// What the link received from the daemon.
#[derive(Debug)]
pub(super) enum Received {
    Control(Control),
    /// The daemon went away; the link is reattaching in the background.
    Detached,
    /// A daemon accepted the execution again. Events sent since the link
    /// detached may have been lost.
    Reattached,
}

/// The daemon refused to take the execution back, so its command must stop.
#[derive(Debug)]
pub(super) struct Refused(String);

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "daemon refused reattachment: {}", self.0)
    }
}

impl std::error::Error for Refused {}

enum Connection {
    Attached(Attached),
    Reattaching(JoinHandle<Result<Attached, Refused>>),
    Refused(String),
}

struct Reattachment {
    paths: Paths,
    request: Reattach,
    /// When the command started, while it runs and the daemon's record
    /// still names it.
    armed: Option<Instant>,
}

/// What the link passes on apart from its other controls, whatever else the
/// wrapper waits for: the space's status, which goes to the terminal, and
/// the cancels of the agent's turn, counted.
#[derive(Clone)]
struct Aside {
    status: Reporter,
    cancels: watch::Sender<u64>,
}

struct Attached {
    writer: OwnedWriteHalf,
    controls: mpsc::Receiver<Result<Control>>,
    reader: JoinHandle<()>,
}

impl Link {
    /// Send `method` and keep the connection for the execution's lifetime.
    /// `limit` bounds the daemon's reply.
    pub(super) async fn open(
        paths: &CommandPaths,
        method: ExecutionMethod,
        limit: Duration,
    ) -> Result<(Self, Body)> {
        let (reader, writer, body) = executions::execute(paths, method, limit).await?;
        Ok((Self::new(reader, writer), body))
    }

    /// Read controls from `reader`, including any already buffered.
    pub(super) fn new(reader: BufReader<OwnedReadHalf>, writer: OwnedWriteHalf) -> Self {
        let aside = Aside {
            status: Reporter::default(),
            cancels: watch::Sender::new(0),
        };
        Self {
            connection: Connection::Attached(Attached::new(reader, writer, aside.clone())),
            reattach: None,
            aside,
            renumbered: None,
        }
    }

    /// The number of the execution's space as the daemon last told it,
    /// else `launched`, the one its plan gave.
    pub(super) fn space_number(&self, launched: SpaceNumber) -> SpaceNumber {
        self.renumbered.unwrap_or(launched)
    }

    /// Name the space by `number` from now on, here and to the daemon it
    /// reattaches to.
    fn renumber(&mut self, number: SpaceNumber) {
        self.renumbered = Some(number);
        if let Some(reattach) = &mut self.reattach {
            reattach.request.space_number = Some(number);
        }
    }

    /// What writes the space's status to the terminal.
    pub(super) fn status(&self) -> &Reporter {
        &self.aside.status
    }

    /// Changes each time the daemon asks the wrapper to cancel its agent's
    /// turn.
    pub(super) fn turn_cancels(&self) -> watch::Receiver<u64> {
        self.aside.cancels.subscribe()
    }

    /// Let the execution reattach once its command is registered; the
    /// request's child and process group are filled in then.
    pub(super) fn allow_reattach(&mut self, paths: &Paths, request: Reattach) {
        self.reattach = Some(Reattachment {
            paths: paths.clone(),
            request,
            armed: None,
        });
    }

    /// Reattach with this child from now on, if the execution allows it.
    pub(super) fn arm(&mut self, child: Option<Identity>, group_id: u32) {
        if let Some(reattach) = &mut self.reattach {
            reattach.request.child = child;
            reattach.request.group_id = group_id;
            reattach.request.awaiting_restore = None;
            reattach.request.between_runs = false;
            reattach.request.reports_status = self.aside.status.reports();
            reattach.armed = Some(Instant::now());
        }
    }

    /// Keep reattaching from a demo's report that its child exited until the
    /// next run registers, whether or not the daemon forgot the child yet.
    pub(super) fn between_runs(&mut self) {
        if let Some(reattach) = &mut self.reattach {
            reattach.request.between_runs = true;
        }
    }

    /// Keep reattaching while the wrapper waits to restore its stopped agent,
    /// so the next daemon continues the wait.
    pub(super) fn await_restore(&mut self, protection: Protection) {
        if let Some(reattach) = &mut self.reattach
            && reattach.armed.is_some()
        {
            reattach.request.awaiting_restore = Some(protection);
        } else {
            self.disarm();
        }
    }

    /// Reattach as an agent given `narrowing`, which it runs under from now on.
    pub(super) fn keep_narrowing(
        &mut self,
        narrowing: crate::config::permissions::PermissionsConfig,
    ) {
        if let Some(reattach) = &mut self.reattach {
            reattach.request.narrowing = narrowing;
        }
    }

    /// Stop reattaching: the daemon's record no longer names a running child.
    pub(super) fn disarm(&mut self) {
        if let Some(reattach) = &mut self.reattach {
            reattach.request.awaiting_restore = None;
            reattach.armed = None;
        }
    }

    /// The connection's descriptor while it is attached, which the wrapper
    /// hands to the binary it continues from.
    pub(super) fn descriptor(&self) -> Option<std::os::fd::BorrowedFd<'_>> {
        use std::os::fd::AsFd as _;
        match &self.connection {
            Connection::Attached(attached) => Some(attached.writer.as_ref().as_fd()),
            Connection::Reattaching(_) | Connection::Refused(_) => None,
        }
    }

    pub(super) fn is_attached(&self) -> bool {
        matches!(self.connection, Connection::Attached(_))
    }

    /// Why the daemon refused this execution, once it has.
    pub(super) fn refusal(&self) -> Option<Refused> {
        match &self.connection {
            Connection::Refused(reason) => Some(Refused(reason.clone())),
            _ => None,
        }
    }

    /// Send an event. While detached the event is dropped, and a failed write
    /// of an armed link is left for the reader to notice as a disconnect;
    /// callers resend after [`Received::Reattached`].
    pub(super) async fn send(&mut self, event: &ExecutionEvent) -> Result<()> {
        let armed = self.armed();
        match &mut self.connection {
            Connection::Attached(attached) => {
                let sent = protocol::write(&mut attached.writer, event).await;
                surfaced(sent, armed)
            }
            Connection::Reattaching(_) if armed => Ok(()),
            Connection::Reattaching(_) => bail!("daemon disconnected"),
            Connection::Refused(reason) => Err(Refused(reason.clone()).into()),
        }
    }

    /// The next control, or a change of connection, keeping the space's
    /// number from a renumbering. Cancel-safe.
    pub(super) async fn recv(&mut self) -> Result<Received> {
        loop {
            match self.receive().await? {
                Received::Control(Control::Renumbered { number }) => self.renumber(number),
                received => return Ok(received),
            }
        }
    }

    async fn receive(&mut self) -> Result<Received> {
        match &mut self.connection {
            Connection::Attached(attached) => {
                let received = attached
                    .controls
                    .recv()
                    .await
                    .unwrap_or_else(|| Err(anyhow!("daemon disconnected")));
                match received {
                    Ok(Control::Detach) | Err(_) if self.armed() => {
                        self.detach();
                        Ok(Received::Detached)
                    }
                    Ok(control) => Ok(Received::Control(control)),
                    Err(error) => Err(error),
                }
            }
            Connection::Reattaching(task) => {
                let reattached = task
                    .await
                    .unwrap_or_else(|error| Err(Refused(format!("reattachment failed: {error}"))));
                match reattached {
                    Ok(attached) => {
                        self.connection = Connection::Attached(attached);
                        Ok(Received::Reattached)
                    }
                    Err(Refused(reason)) => {
                        self.connection = Connection::Refused(reason.clone());
                        Err(Refused(reason).into())
                    }
                }
            }
            Connection::Refused(reason) => Err(Refused(reason.clone()).into()),
        }
    }

    /// The next control where the execution cannot reattach.
    pub(super) async fn control(&mut self) -> Result<Control> {
        match self.recv().await? {
            Received::Control(control) => Ok(control),
            Received::Detached | Received::Reattached => bail!("daemon disconnected"),
        }
    }

    fn armed(&self) -> bool {
        self.reattach
            .as_ref()
            .is_some_and(|reattach| reattach.armed.is_some())
    }

    fn detach(&mut self) {
        let reattach = self.reattach.as_ref().expect("an armed link can reattach");
        let task = tokio::spawn(reattach_with_backoff(
            reattach.paths.clone(),
            reattach.request.clone(),
            reattach
                .armed
                .expect("an armed link has started its command"),
            self.aside.clone(),
        ));
        self.connection = Connection::Reattaching(task);
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        if let Connection::Reattaching(task) = &self.connection {
            task.abort();
        }
    }
}

impl Attached {
    fn new(reader: BufReader<OwnedReadHalf>, writer: OwnedWriteHalf, aside: Aside) -> Self {
        let (sender, controls) = mpsc::channel(4);
        Self {
            writer,
            controls,
            reader: tokio::spawn(read_controls(reader, sender, aside)),
        }
    }
}

impl Drop for Attached {
    fn drop(&mut self) {
        self.reader.abort();
    }
}

/// Pass on each control but those that go `aside`.
async fn read_controls(
    mut reader: BufReader<OwnedReadHalf>,
    controls: mpsc::Sender<Result<Control>>,
    aside: Aside,
) {
    loop {
        let control = match protocol::read::<Control>(&mut reader).await {
            Ok(Control::ProgramStatus { status: report }) => {
                aside.status.report(report);
                continue;
            }
            Ok(Control::CancelTurn) => {
                aside.cancels.send_modify(|cancels| *cancels += 1);
                continue;
            }
            control => control,
        };
        let failed = control.is_err();
        if controls.send(control).await.is_err() || failed {
            break;
        }
    }
}

/// Retry until a daemon answers; only its answer can refuse the execution.
async fn reattach_with_backoff(
    paths: Paths,
    mut request: Reattach,
    started: Instant,
    aside: Aside,
) -> Result<Attached, Refused> {
    let (paths, aside) = (&paths, &aside);
    let reattach = || {
        request.running_ms = started.elapsed().as_millis().try_into().unwrap_or(u64::MAX);
        let request = request.clone();
        async move {
            let answered = attempt(paths, &request, aside).await.transpose();
            answered.ok_or(Unreachable)
        }
    };
    shoal_retry::until_ok(reattach_retries(), reattach).await
}

/// The waits of a detached wrapper before it asks for a daemon again. They
/// are spread, so the wrappers of a restarted daemon do not all reattach at
/// once.
fn reattach_retries() -> ExponentialBuilder {
    ExponentialBuilder::new()
        .with_min_delay(timing::REATTACH_RETRY_INITIAL)
        .with_max_delay(timing::REATTACH_RETRY_MAX)
        .with_jitter()
}

/// No daemon accepts the request yet.
struct Unreachable;

/// `None` while no daemon is accepting the request.
async fn attempt(
    paths: &Paths,
    request: &Reattach,
    aside: &Aside,
) -> Result<Option<Attached>, Refused> {
    match executions::reattach(paths, request).await {
        Reattached::Attached(reader, writer) => {
            Ok(Some(Attached::new(reader, writer, aside.clone())))
        }
        Reattached::Unreachable => Ok(None),
        Reattached::Refused(reason) => Err(Refused(reason)),
    }
}

/// What a write's caller hears of it. An armed link leaves a failed write
/// to its reader, which notices the disconnect; a frame too large to send
/// is no disconnect, so its caller hears of it whatever the link.
fn surfaced(sent: Result<()>, armed: bool) -> Result<()> {
    match sent {
        Err(error) if armed && error.downcast_ref::<protocol::FrameTooLarge>().is_none() => Ok(()),
        sent => sent,
    }
}

#[cfg(test)]
mod tests;
