//! A pseudo-terminal the daemon makes for a user on another machine.
use std::{io, os::fd::OwnedFd};

use anyhow::{Context as _, Result};
use rustix::{
    fs::{Mode, OFlags},
    io::{Errno, FdFlags},
    pty::OpenptFlags,
    termios::Winsize,
};
use shoal_protocol::attaching::TerminalSize;
use tokio::io::unix::AsyncFd;

/// The controlling side of a pseudo-terminal. Dropping it hangs up the
/// terminal, which signals the session that runs on it.
pub(super) struct Pty(AsyncFd<OwnedFd>);

/// Open a pseudo-terminal of `size`, returning its controlling side and its
/// terminal side, neither of which a process this one starts inherits but
/// as its standard streams.
pub(super) fn open(size: Option<TerminalSize>) -> Result<(Pty, OwnedFd)> {
    let controller = controller().context("open a terminal")?;
    let terminal = terminal_side(&controller).context("open a terminal's device")?;
    if let Some(size) = size {
        rustix::termios::tcsetwinsize(&controller, winsize(size)).context("size a terminal")?;
    }
    // SAFETY: the `OwnedFd` keeps its descriptor open, naming the same
    // terminal, until the `AsyncFd` drops it.
    let controller = unsafe { AsyncFd::register(controller) };
    let controller = controller.map_err(io::Error::from)?;
    Ok((Pty(controller), terminal))
}

/// A new pseudo-terminal's controlling side, closed on exec and
/// non-blocking, which `posix_openpt`'s flags cannot ask for everywhere.
fn controller() -> rustix::io::Result<OwnedFd> {
    let controller = rustix::pty::openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY)?;
    rustix::io::fcntl_setfd(&controller, FdFlags::CLOEXEC)?;
    let flags = rustix::fs::fcntl_getfl(&controller)?;
    rustix::fs::fcntl_setfl(&controller, flags | OFlags::NONBLOCK)?;
    rustix::pty::grantpt(&controller)?;
    rustix::pty::unlockpt(&controller)?;
    Ok(controller)
}

/// The terminal side of `controller`, which becomes no controlling terminal
/// of this process.
fn terminal_side(controller: &OwnedFd) -> rustix::io::Result<OwnedFd> {
    let name = rustix::pty::ptsname(controller, Vec::new())?;
    let flags = OFlags::RDWR | OFlags::NOCTTY | OFlags::CLOEXEC;
    rustix::fs::open(name.as_c_str(), flags, Mode::empty())
}

impl Pty {
    /// What the terminal's processes wrote next; 0 once none has it open.
    pub(super) async fn read(&self, buffer: &mut [u8]) -> io::Result<usize> {
        loop {
            let mut ready = self.0.readable().await?;
            let read = ready.try_io(|fd| match rustix::io::read(fd.get_ref(), &mut *buffer) {
                // The terminal side closed, as once its processes exited.
                Err(Errno::IO) => Ok(0),
                read => Ok(read?),
            });
            if let Ok(read) = read {
                return read;
            }
        }
    }

    /// Type `bytes` into the terminal.
    pub(super) async fn write_all(&self, mut bytes: &[u8]) -> io::Result<()> {
        while !bytes.is_empty() {
            let mut ready = self.0.writable().await?;
            let written = ready.try_io(|fd| Ok(rustix::io::write(fd.get_ref(), bytes)?));
            if let Ok(written) = written {
                bytes = &bytes[written?..];
            }
        }
        Ok(())
    }

    /// Give the terminal `size`, which signals its foreground processes.
    pub(super) fn resize(&self, size: TerminalSize) -> io::Result<()> {
        Ok(rustix::termios::tcsetwinsize(
            self.0.get_ref(),
            winsize(size),
        )?)
    }
}

fn winsize(size: TerminalSize) -> Winsize {
    Winsize {
        ws_row: size.rows,
        ws_col: size.columns,
        ws_xpixel: 0,
        ws_ypixel: 0,
    }
}
