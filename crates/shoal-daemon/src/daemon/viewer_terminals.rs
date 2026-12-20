//! Terminals the daemon makes for viewers on other machines, or devices,
//! to see a place here, which run one of Shoal's workers. The viewer
//! leaving hangs up the terminal and leaves the place running.
mod attaching;
mod pasting;
mod pty;

use std::{
    ffi::OsString,
    mem::ManuallyDrop,
    os::fd::{AsRawFd as _, BorrowedFd, FromRawFd as _, OwnedFd, RawFd},
    path::Path,
    process::{ExitStatus, Stdio},
    sync::Arc,
    time::Duration,
};

use anyhow::{Context as _, Result};
use futures_util::{SinkExt as _, StreamExt as _};
use rustix::io::FdFlags;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    attaching::{AttachCodec, AttachReport, FromSession, Terminal, ToSession},
    protocol::{self, Body, Response},
};
use tokio::{
    io::{AsyncBufReadExt as _, BufReader, Lines},
    net::{
        UnixStream,
        unix::{OwnedReadHalf, OwnedWriteHalf},
    },
    process::Child,
    sync::mpsc,
    task::JoinHandle,
};
use tokio_util::codec::{FramedRead, FramedWrite};

use self::{
    pasting::{Pasted, Pastes},
    pty::Pty,
};
use crate::daemon::{Manager, answer::OperationGuard};

/// The most bytes of the terminal's output one frame carries.
const CHUNK: usize = 64 << 10;

/// How long the terminal's processes may write after the worker exited, as
/// a host's client that prints a last line, before the viewer hears it
/// ended.
const LAST_OUTPUT: Duration = Duration::from_secs(1);

/// How long a worker whose viewer went has to end on the hangup before it
/// is killed.
const HANGUP_GRACE: Duration = Duration::from_secs(5);

/// The descriptor a worker that reports writes its [`AttachReport`]s to.
pub(crate) const REPORT: i32 = 3;

/// A worker running for a viewer on a terminal of its own.
pub(crate) struct ViewerTerminal {
    pty: Arc<Pty>,
    worker: Child,
    /// Where an attach reports the session it chose and whether it left it
    /// open, until it closes it.
    report: Option<Lines<BufReader<UnixStream>>>,
    /// How the worker exited, while its terminal may still show more.
    exited: Option<ExitStatus>,
    screen: Vec<u8>,
    /// The space whose attached files the viewer pastes; none for a demo.
    pastes_from: Option<SpaceId>,
}

/// What a viewer's terminal does next.
enum Step {
    /// It shows the viewer this.
    Show(FromSession),
    /// Its worker ended so.
    Ended(ExitStatus),
}

impl Manager {
    /// Answer the request `id` with `answer`, then carry `terminal`'s
    /// output, and what its worker reports, to the viewer on `stream`, and
    /// the viewer's keys and size to it, until the worker ends, which sends
    /// its exit code, or the viewer goes, `until` resolves or a daemon
    /// restart closes it, which hangs the terminal up.
    pub(crate) async fn relay_viewer_terminal(
        self: Arc<Self>,
        stream: UnixStream,
        (id, answer): (u64, Body),
        mut terminal: ViewerTerminal,
        until: impl Future<Output = ()>,
        startup: OperationGuard,
    ) -> Result<()> {
        let (reader, mut writer) = stream.into_split();
        protocol::write(&mut writer, &Response::new(id, answer)).await?;
        drop(startup);
        let mut viewer = Viewing {
            manager: &self,
            writer: FramedWrite::new(writer, AttachCodec::default()),
        };
        let pastes = match terminal.pastes_from.clone() {
            Some(space) => Pastes::from_space(self.clone(), space),
            None => Pastes::none(),
        };
        let mut input = ViewerInput::start(terminal.pty.clone(), reader, pastes);
        let mut until = std::pin::pin!(until);
        loop {
            let next = tokio::select! {
                next = terminal.next(&mut input) => next?,
                () = &mut until => None,
            };
            match next {
                Some(Step::Show(frame)) => {
                    if !viewer.send(frame).await? {
                        return terminal.hang_up(input).await;
                    }
                }
                Some(Step::Ended(status)) => {
                    input.stop().await;
                    let code = crate::execution::exit_code(status);
                    return viewer.send(FromSession::Exited(code)).await.map(drop);
                }
                None => return terminal.hang_up(input).await,
            }
        }
    }
}

/// Whether a worker reports to [`REPORT`].
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reports {
    Yes,
    No,
}

impl ViewerTerminal {
    /// Start `argv`, a worker, in `dir` as the user on a terminal made for
    /// `viewer`, with the descriptor [`REPORT`] open for its reports when it
    /// `reports`.
    pub(crate) fn start(
        argv: &[OsString],
        viewer: &Terminal,
        dir: &Path,
        reports: Reports,
    ) -> Result<Self> {
        let (pty, terminal) = pty::open(viewer.size)?;
        let pair = match reports {
            Reports::Yes => Some(std::os::unix::net::UnixStream::pair()?),
            Reports::No => None,
        };
        let reported = pair.as_ref().map(|(_, reported)| reported.as_raw_fd());
        let mut command = worker_command(argv, viewer.term.as_deref(), terminal, reported)?;
        command.current_dir(dir);
        let worker = command.spawn().context("start the viewer's terminal")?;
        let report = match pair {
            Some((report, reported)) => {
                // The worker holds its own.
                drop(reported);
                report.set_nonblocking(true)?;
                Some(BufReader::new(UnixStream::from_std(report)?).lines())
            }
            None => None,
        };
        Ok(Self {
            pty: Arc::new(pty),
            worker,
            report,
            exited: None,
            screen: vec![0; CHUNK],
            pastes_from: None,
        })
    }

    /// The terminal, whose viewer pastes the attached files of `space`.
    pub(crate) fn pasting_from(self, space: SpaceId) -> Self {
        Self {
            pastes_from: Some(space),
            ..self
        }
    }

    /// What the terminal shows the viewer next; none once the viewer goes,
    /// as `input` tells.
    async fn next(&mut self, input: &mut ViewerInput) -> Result<Option<Step>> {
        loop {
            tokio::select! {
                read = self.pty.read(&mut self.screen) => {
                    let step = match read? {
                        0 => self.last_step().await?,
                        read => Step::Show(FromSession::Screen(self.screen[..read].to_vec())),
                    };
                    return Ok(Some(step));
                }
                report = next_report(&mut self.report), if self.report.is_some() => match report? {
                    Some(report) => return Ok(Some(Step::Show(shown_report(report)))),
                    None => self.report = None,
                },
                heard = input.heard() => match heard {
                    Heard::Gone => return Ok(None),
                    Heard::Notice(notice) => {
                        return Ok(Some(Step::Show(FromSession::Screen(notice))));
                    }
                },
                status = self.worker.wait(), if self.exited.is_none() => {
                    self.exited = Some(status?);
                }
                () = tokio::time::sleep(LAST_OUTPUT), if self.exited.is_some() => {
                    return Ok(Some(self.last_step().await?));
                }
            }
        }
    }

    /// The step after the terminal's last output: a report the worker
    /// wrote before it exited, which the viewer hears before the end, else
    /// the end.
    async fn last_step(&mut self) -> Result<Step> {
        match self.last_report().await? {
            Some(report) => Ok(Step::Show(shown_report(report))),
            None => Ok(Step::Ended(self.ended().await?)),
        }
    }

    /// The worker's next report, once its terminal shows no more: none
    /// once it closes its report, or [`LAST_OUTPUT`] after it exited, as
    /// when a process it started holds the report open.
    async fn last_report(&mut self) -> Result<Option<AttachReport>> {
        while self.report.is_some() {
            tokio::select! {
                report = next_report(&mut self.report) => match report? {
                    Some(report) => return Ok(Some(report)),
                    None => self.report = None,
                },
                status = self.worker.wait(), if self.exited.is_none() => {
                    self.exited = Some(status?);
                }
                () = tokio::time::sleep(LAST_OUTPUT), if self.exited.is_some() => {
                    self.report = None;
                }
            }
        }
        Ok(None)
    }

    /// How the worker exited.
    async fn ended(&mut self) -> Result<ExitStatus> {
        match self.exited {
            Some(status) => Ok(status),
            None => Ok(self.worker.wait().await?),
        }
    }

    /// Hang up the terminal, whose viewer went, so the host's client on it
    /// detaches and leaves the place running, and wait for the worker to
    /// end, killing it once it outlasts [`HANGUP_GRACE`].
    async fn hang_up(self, input: ViewerInput) -> Result<()> {
        // Once it ends, nothing else holds the terminal open.
        input.stop().await;
        let Self {
            pty, mut worker, ..
        } = self;
        drop(pty);
        if tokio::time::timeout(HANGUP_GRACE, worker.wait())
            .await
            .is_err()
        {
            worker.kill().await?;
        }
        Ok(())
    }
}

/// The frame that shows the viewer what the attach reported.
fn shown_report(report: AttachReport) -> FromSession {
    match report {
        AttachReport::Chosen(chosen) => FromSession::Session(chosen),
        AttachReport::Conversation => FromSession::Conversation,
        AttachReport::Left { open } => FromSession::Left(open),
        AttachReport::Moved { machine } => FromSession::Moved(machine),
    }
}

/// The next report the attach writes on `report`; none once it closes.
async fn next_report(
    report: &mut Option<Lines<BufReader<UnixStream>>>,
) -> Result<Option<AttachReport>> {
    let Some(report) = report else {
        return Ok(None);
    };
    match report.next_line().await? {
        Some(line) => Ok(Some(
            serde_json::from_str(&line).context("the attach's report")?,
        )),
        None => Ok(None),
    }
}

/// The command that runs `argv`, a worker, as the user on `terminal`,
/// with the viewer's `TERM`, `term`, keeping `reported`, when given, open
/// as its report descriptor.
fn worker_command(
    argv: &[OsString],
    term: Option<&str>,
    terminal: OwnedFd,
    reported: Option<RawFd>,
) -> Result<tokio::process::Command> {
    let mut command = tokio::process::Command::new(&argv[0]);
    shoal_core::env::hand_down(command.as_std_mut());
    command
        .args(&argv[1..])
        .env("TERM", term.unwrap_or("xterm-256color"))
        .env_remove(shoal_protocol::env::SCOPE_TOKEN)
        .stdin(Stdio::from(terminal.try_clone()?))
        .stdout(Stdio::from(terminal.try_clone()?))
        .stderr(Stdio::from(terminal))
        .kill_on_drop(true);
    // The terminal is no host's, whatever host's place or server this
    // daemon started in: a host reaches the place it shows through the
    // server the place records.
    for places in crate::terminal::hosts().filter_map(|host| host.places()) {
        let variables = places.place_variables().iter();
        for variable in variables.chain(places.server_variables()) {
            command.env_remove(variable);
        }
    }
    // SAFETY: the hook makes only system calls, which are
    // async-signal-safe, and allocates nothing.
    unsafe {
        command.pre_exec(move || controlling_terminal(reported));
    }
    Ok(command)
}

/// Make the terminal on standard input this new process's controlling
/// terminal, in a session of its own, and keep `report`, when given, open
/// across exec as [`REPORT`]. Runs between fork and exec.
fn controlling_terminal(report: Option<RawFd>) -> std::io::Result<()> {
    rustix::process::setsid()?;
    rustix::process::ioctl_tiocsctty(rustix::stdio::stdin())?;
    let Some(report) = report else {
        return Ok(());
    };
    // SAFETY: the parent keeps `report` open until the worker started, so
    // this process holds a copy of it.
    let report = unsafe { BorrowedFd::borrow_raw(report) };
    if report.as_raw_fd() == REPORT {
        // dup2 onto itself would keep close-on-exec.
        return Ok(rustix::io::fcntl_setfd(report, FdFlags::empty())?);
    }
    // SAFETY: the number REPORT is this process's to replace, which dup2
    // does, and `ManuallyDrop` never closes the copy it puts there.
    let mut kept = ManuallyDrop::new(unsafe { OwnedFd::from_raw_fd(REPORT) });
    // dup2's copy is not closed on exec.
    Ok(rustix::io::dup2(report, &mut kept)?)
}

/// The viewer's keys, sizes and pastes: one task reads them as they come
/// and ends once the viewer goes, and another types them into the terminal,
/// so a paste the terminal takes slowly holds up neither what it shows nor
/// noticing that the viewer went.
struct ViewerInput {
    reading: JoinHandle<()>,
    typing: JoinHandle<()>,
    /// What typing tells the viewer, such as a paste it could not type.
    notices: mpsc::UnboundedReceiver<Vec<u8>>,
}

impl ViewerInput {
    fn start(pty: Arc<Pty>, reader: OwnedReadHalf, pastes: Pastes) -> Self {
        // Unbounded, so reading never waits for typing: what waits is what
        // the viewer typed.
        let (sender, typed) = mpsc::unbounded_channel();
        let (notify, notices) = mpsc::unbounded_channel();
        let typist = Typist {
            pty,
            pastes,
            notify,
        };
        Self {
            reading: tokio::spawn(read_input(reader, sender)),
            typing: tokio::spawn(typist.type_input(typed)),
            notices,
        }
    }

    /// What the viewer hears next from its input: that it went, which
    /// ends polling, or a notice of typing.
    async fn heard(&mut self) -> Heard {
        tokio::select! {
            _ = &mut self.reading => Heard::Gone,
            Some(notice) = self.notices.recv() => Heard::Notice(notice),
        }
    }

    /// Stop reading and typing, once neither holds the terminal.
    async fn stop(self) {
        self.reading.abort();
        self.typing.abort();
        let _ = self.typing.await;
    }
}

/// Pass the viewer's frames on `reader` to `typed` until the viewer goes.
async fn read_input(reader: OwnedReadHalf, typed: mpsc::UnboundedSender<ToSession>) {
    let mut frames = FramedRead::new(reader, AttachCodec::default());
    while let Some(Ok(frame)) = frames.next().await {
        if typed.send(frame).is_err() {
            return;
        }
    }
}

/// What a viewer's input tells it.
enum Heard {
    Gone,
    Notice(Vec<u8>),
}

/// What types the viewer's input into the terminal.
struct Typist {
    pty: Arc<Pty>,
    pastes: Pastes,
    notify: mpsc::UnboundedSender<Vec<u8>>,
}

impl Typist {
    /// Type the viewer's keys and pastes into the terminal and give it each
    /// new size, in turn. A terminal whose processes ended takes no keys,
    /// which go nowhere then; the relay reports the end.
    async fn type_input(self, mut typed: mpsc::UnboundedReceiver<ToSession>) {
        while let Some(frame) = typed.recv().await {
            let _ = match frame {
                ToSession::Keys(keys) => self.pty.write_all(&keys).await,
                ToSession::Resize(size) => self.pty.resize(size),
                ToSession::PasteFile(id) => match self.pastes.paste(id).await {
                    Pasted::Typed(keys) => self.pty.write_all(&keys).await,
                    Pasted::Notice(notice) => {
                        let _ = self.notify.send(notice);
                        Ok(())
                    }
                },
            };
        }
    }
}

/// Where a worker's terminal writes for its viewer: the viewer's connection.
struct Viewing<'a> {
    manager: &'a Manager,
    writer: FramedWrite<OwnedWriteHalf, AttachCodec<FromSession>>,
}

impl Viewing<'_> {
    /// Send `frame` under a daemon operation of its own, so a viewer's
    /// terminal holds off a restart only while it writes; `false` once a
    /// restart holds operations off, which ends it.
    async fn send(&mut self, frame: FromSession) -> Result<bool> {
        let Some(_operation) = self.manager.gates.try_operation() else {
            return Ok(false);
        };
        // A viewer that went ends the worker as a hangup does.
        Ok(self.writer.send(frame).await.is_ok())
    }
}

#[cfg(test)]
mod tests;
