//! An agent's wrapper whose binary an upgrade replaced continues from the
//! installed one, keeping its process, terminal and daemon connection. The
//! daemon sends nothing between its resume and the restored child's start,
//! so the handover loses no control.
use crate::paths::StateFiles;
use shoal_ids::space_ids::SpaceId;
use std::{
    os::{
        fd::{AsRawFd as _, BorrowedFd, FromRawFd as _, RawFd},
        unix::process::CommandExt as _,
    },
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail, ensure};
use rustix::fs::FileType;
use tokio::io::BufReader;

use super::{Mode, link::Link};
use crate::{
    env,
    fsutil::{FileIdentity, descriptors::set_inherited},
    model::ExecutionPlan,
    paths::Paths,
    process::executable::Invoked,
    protocol::{Control, ExecutionEvent, timing},
    releases::{Releases, Replacement},
    sessions::Origin,
    workers::{Worker, internal_arguments},
};

/// The binary the wrapper continues from: the installed one, once an
/// upgrade put it in place of the wrapper's own, while `link` can hand its
/// connection over and the daemon runs that binary.
pub(super) fn installed(link: &Link, daemon: Option<FileIdentity>) -> Option<PathBuf> {
    link.descriptor()?;
    let installed = crate::installed::started().installed()?;
    runs_daemon_binary(installed, daemon).then(|| installed.to_owned())
}

/// Whether `candidate` is the binary the daemon runs, from whatever path, so
/// it speaks the daemon's protocol: another release could wait for the
/// daemon's update, which waits in turn for the restored agent to start.
fn runs_daemon_binary(candidate: &Path, daemon: Option<FileIdentity>) -> bool {
    daemon.is_some_and(|daemon| FileIdentity::of(candidate).is_ok_and(|file| file == daemon))
}

/// How long the installed binary may prepare the agent it restores: its
/// terminal lookup and secret and key commands run while the daemon awaits
/// the agent's start without taking stops.
pub(super) const PREPARATION_LIMIT: std::time::Duration = std::time::Duration::from_secs(60);

/// `prepare`, unless it takes longer than [`PREPARATION_LIMIT`]; the agent
/// then stays stopped for `shoal resume`.
pub(super) async fn within_preparation_limit<T>(
    prepare: impl std::future::Future<Output = Result<T>>,
) -> Result<T> {
    tokio::time::timeout(PREPARATION_LIMIT, prepare)
        .await
        .map_err(|_| {
            anyhow::anyhow!(
                "preparing the agent took longer than {}s; resume it with shoal resume",
                PREPARATION_LIMIT.as_secs()
            )
        })?
}

/// Refuse an agent that `recovery` cannot restore, as when its
/// `resume_command` went while it ran; its record stays.
pub(super) fn ensure_restorable(recovery: &super::recovery::Recovery) -> Result<()> {
    ensure!(
        recovery.automatic && !recovery.command.is_empty(),
        "{} has no command to resume its session; configure its [agents.profiles.<name>] resume_command, then resume it with shoal resume",
        recovery.agent
    );
    Ok(())
}

/// The agent a wrapper hands over, which the binary it continues from
/// restores.
pub(super) struct Handover<'a> {
    pub(crate) workspace: &'a SpaceId,
    pub(crate) agent: &'a super::TrackedAgent,
    /// The agent as the daemon saved it, which it restores.
    pub(crate) saved: Option<&'a shoal_protocol::executions::LastSession>,
    /// As [`super::TakenOver::first_launch`].
    pub(crate) first_launch: Option<&'a [std::ffi::OsString]>,
    /// Whether the wrapper ends the session it runs in.
    pub(crate) ends_session: bool,
}

/// Replace this wrapper with `installed`, handing it `link` and the agent.
/// Returns only on failure, after which the wrapper finishes.
pub(super) fn exec(
    paths: &Paths,
    installed: &Path,
    link: &Link,
    mode: &Mode,
    handover: Handover<'_>,
) -> anyhow::Error {
    let Some(connection) = link.descriptor() else {
        return anyhow::anyhow!("the daemon connection is not attached");
    };
    match continue_with(paths, installed, connection, mode, handover) {
        Ok(error) => anyhow::Error::new(error),
        Err(error) => error,
    }
    .context("continue with the installed shoal")
}

/// Exec `installed` as the take-over worker over descriptor `connection`;
/// the error exec returned, or the failure before it.
fn continue_with(
    paths: &Paths,
    installed: &Path,
    connection: BorrowedFd<'_>,
    mode: &Mode,
    handover: Handover<'_>,
) -> Result<std::io::Error> {
    let log = match mode {
        Mode::Detached { log, .. } => Some(log.as_path()),
        _ => None,
    };
    // Not `internal_command`: its program is this process's executable,
    // which the update that brought `installed` may have removed.
    let arguments = internal_arguments(
        paths,
        false,
        Worker::TakeOver {
            workspace: handover.workspace,
            agent: handover.agent,
            connection: connection.as_raw_fd(),
            saved: handover.saved,
            log,
            first_launch: handover.first_launch,
        },
    );
    // The replacement holds the new copy's lock open until the exec.
    let replacement = replacement(paths, installed)?;
    let mut command = running(replacement.as_ref(), installed);
    command.args(arguments);
    if handover.ends_session {
        command.env(env::ENDS_SESSION, "1");
    }
    set_inherited(connection, true)?;
    // The installed binary writes to the same output after this.
    let _ = std::io::Write::flush(&mut std::io::stdout());
    Ok(command.exec())
}

/// What a wrapper that runs from a release copy replaces itself with to
/// continue from `installed`: a copy of that release, so that removing it
/// later leaves the agent its access. The wrapper keeps the lock on the copy
/// it started from as well, since macOS may keep judging the process by the
/// program it started with. None for a wrapper that runs its release itself.
fn replacement(paths: &Paths, installed: &Path) -> Result<Option<Replacement>> {
    if !crate::releases::holds_locks() {
        return Ok(None);
    }
    let releases = Releases::new(paths.releases());
    let invoked = Invoked::at(installed.to_owned());
    Ok(Some(Replacement::of(
        Some(&releases),
        installed.to_owned(),
        &invoked,
    )?))
}

/// The command that runs `replacement` with the variables it hands over, or
/// `installed` itself.
fn running(replacement: Option<&Replacement>, installed: &Path) -> std::process::Command {
    let program = replacement.map_or(installed, |replacement| &replacement.program);
    let mut command = std::process::Command::new(program);
    env::hand_down(&mut command);
    let Some(replacement) = replacement else {
        return command;
    };
    command.envs(
        replacement
            .variables
            .iter()
            .map(|(name, value)| (*name, value)),
    );
    command
}

/// The daemon connection a wrapper handed over at descriptor `fd`, closed to
/// the programs this process starts.
pub(super) fn connection(fd: RawFd) -> Result<Link> {
    ensure!(
        fd > 2 && is_socket(fd),
        "descriptor {fd} is not a daemon connection"
    );
    // SAFETY: the wrapper this process continues handed it the open
    // descriptor, which nothing else in this process owns.
    let stream = unsafe { std::os::unix::net::UnixStream::from_raw_fd(fd) };
    set_inherited(&stream, false)?;
    stream.set_nonblocking(true)?;
    let (reader, writer) = tokio::net::UnixStream::from_std(stream)
        .context("adopt the daemon connection")?
        .into_split();
    Ok(Link::new(BufReader::new(reader), writer))
}

fn is_socket(fd: RawFd) -> bool {
    // SAFETY: the wrapper this process continues handed `fd` over open,
    // and nothing in this process closes it while fstat reads it.
    let fd = unsafe { BorrowedFd::borrow_raw(fd) };
    rustix::fs::fstat(fd)
        .is_ok_and(|status| FileType::from_raw_mode(status.st_mode) == FileType::Socket)
}

/// Register the execution again over `link` from `place`, where this
/// process runs, returning its plan.
pub(super) async fn register_again(
    link: &mut Link,
    place: Option<Origin>,
) -> Result<ExecutionPlan> {
    link.send(&ExecutionEvent::Register {
        origin: place.map(Box::new),
    })
    .await?;
    let answer = tokio::time::timeout(timing::EXECUTION_START_TIMEOUT, link.control())
        .await
        .context("the daemon did not answer the registration")??;
    match answer {
        Control::Registered { plan } => Ok(*plan),
        Control::Stop {
            cause: Some(cause), ..
        } => bail!("the daemon refused the agent: {cause}"),
        control => bail!("unexpected answer to the registration: {control:?}"),
    }
}

#[cfg(test)]
mod tests;
