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

const CHUNK: usize = 64 << 10;

const LAST_OUTPUT: Duration = Duration::from_secs(1);

const HANGUP_GRACE: Duration = Duration::from_secs(5);

pub(crate) const REPORT: i32 = 3;

pub(crate) struct ViewerTerminal {
    pty: Arc<Pty>,
    worker: Child,
    report: Option<Lines<BufReader<UnixStream>>>,
    exited: Option<ExitStatus>,
    screen: Vec<u8>,
    pastes_from: Option<SpaceId>,
}

enum Step {
    Show(FromSession),
    Ended(ExitStatus),
}

impl Manager {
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

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reports {
    Yes,
    No,
}

impl ViewerTerminal {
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

    pub(crate) fn pasting_from(self, space: SpaceId) -> Self {
        Self {
            pastes_from: Some(space),
            ..self
        }
    }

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

    async fn last_step(&mut self) -> Result<Step> {
        match self.last_report().await? {
            Some(report) => Ok(Step::Show(shown_report(report))),
            None => Ok(Step::Ended(self.ended().await?)),
        }
    }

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

    async fn ended(&mut self) -> Result<ExitStatus> {
        match self.exited {
            Some(status) => Ok(status),
            None => Ok(self.worker.wait().await?),
        }
    }

    async fn hang_up(self, input: ViewerInput) -> Result<()> {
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

fn shown_report(report: AttachReport) -> FromSession {
    match report {
        AttachReport::Chosen(chosen) => FromSession::Session(chosen),
        AttachReport::Conversation => FromSession::Conversation,
        AttachReport::Left { open } => FromSession::Left(open),
        AttachReport::Moved { machine } => FromSession::Moved(machine),
    }
}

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

/// Runs between fork and exec.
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
    Ok(rustix::io::dup2(report, &mut kept)?)
}

/// Reading and typing are separate tasks, so a paste the terminal takes slowly
/// holds up neither what it shows nor noticing that the viewer went.
struct ViewerInput {
    reading: JoinHandle<()>,
    typing: JoinHandle<()>,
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

    async fn heard(&mut self) -> Heard {
        tokio::select! {
            _ = &mut self.reading => Heard::Gone,
            Some(notice) = self.notices.recv() => Heard::Notice(notice),
        }
    }

    async fn stop(self) {
        self.reading.abort();
        self.typing.abort();
        let _ = self.typing.await;
    }
}

async fn read_input(reader: OwnedReadHalf, typed: mpsc::UnboundedSender<ToSession>) {
    let mut frames = FramedRead::new(reader, AttachCodec::default());
    while let Some(Ok(frame)) = frames.next().await {
        if typed.send(frame).is_err() {
            return;
        }
    }
}

enum Heard {
    Gone,
    Notice(Vec<u8>),
}

struct Typist {
    pty: Arc<Pty>,
    pastes: Pastes,
    notify: mpsc::UnboundedSender<Vec<u8>>,
}

impl Typist {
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

struct Viewing<'a> {
    manager: &'a Manager,
    writer: FramedWrite<OwnedWriteHalf, AttachCodec<FromSession>>,
}

impl Viewing<'_> {
    async fn send(&mut self, frame: FromSession) -> Result<bool> {
        let Some(_operation) = self.manager.gates.try_operation() else {
            return Ok(false);
        };
        Ok(self.writer.send(frame).await.is_ok())
    }
}

#[cfg(test)]
mod tests;
