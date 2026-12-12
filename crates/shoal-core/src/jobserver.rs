//! A build's make jobserver over a fifo, which GNU make, cargo, rustc,
//! ninja and GCC's LTO follow. `docs/design/queue.md` says under
//! Concurrency how Shoal sets its tokens.
use std::{
    ffi::OsString,
    io::ErrorKind,
    os::fd::OwnedFd,
    path::{Path, PathBuf},
    sync::Mutex,
};

use anyhow::{Context, Result, ensure};
use rustix::fs::{Mode, OFlags};
pub use shoal_protocol::runs::Tokens;

/// Make reads the first, cargo the second before it.
const VARIABLES: [&str; 2] = ["MAKEFLAGS", "CARGO_MAKEFLAGS"];

/// Make writes this byte; clients give back the byte they read.
const TOKEN: u8 = b'+';

/// Clients split the flags on whitespace, so the fifo's path holds none,
/// whatever the state directory's.
const FIFO_PARENT: &str = "/tmp";

#[derive(Debug)]
struct Fifo {
    _removed_with_the_fifo: tempfile::TempDir,
    path: PathBuf,
    /// Read-write, so clients' opens never block and a read never sees the
    /// end while no client has it open.
    file: OwnedFd,
}

impl Fifo {
    fn create_in(parent: &Path) -> Result<Self> {
        std::fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
        let dir = tempfile::Builder::new()
            .prefix("jobserver-")
            .tempdir_in(parent)
            .with_context(|| format!("create a directory in {}", parent.display()))?;
        let path = dir.path().join("fifo");
        let whitespace = path.to_string_lossy().contains(char::is_whitespace);
        ensure!(
            !whitespace,
            "a jobserver's fifo path {} holds whitespace",
            path.display()
        );
        rustix::fs::mkfifoat(rustix::fs::CWD, &path, Mode::RUSR | Mode::WUSR)
            .with_context(|| format!("create the fifo {}", path.display()))?;
        let flags = OFlags::RDWR | OFlags::NONBLOCK | OFlags::CLOEXEC;
        let file = rustix::fs::open(&path, flags, Mode::empty())
            .with_context(|| format!("open the fifo {}", path.display()))?;
        Ok(Self {
            _removed_with_the_fifo: dir,
            path,
            file,
        })
    }

    fn flags(&self) -> OsString {
        let mut flags = OsString::from("-j --jobserver-auth=fifo:");
        flags.push(&self.path);
        flags
    }

    fn idle(&self) -> Result<u32> {
        let bytes = rustix::io::ioctl_fionread(&self.file).context("count a fifo's tokens")?;
        Ok(u32::try_from(bytes).unwrap_or(u32::MAX))
    }

    fn put(&self, tokens: u32) -> Result<()> {
        let bytes = vec![TOKEN; tokens as usize];
        let mut written = 0;
        while written < bytes.len() {
            written += rustix::io::write(&self.file, &bytes[written..])
                .context("put tokens into a fifo")?;
        }
        Ok(())
    }

    fn take_at_most(&self, tokens: u32) -> Result<u32> {
        let mut bytes = vec![0; tokens as usize];
        match rustix::io::read(&self.file, &mut bytes) {
            Ok(read) => Ok(u32::try_from(read).unwrap_or(u32::MAX)),
            Err(error) if std::io::Error::from(error).kind() == ErrorKind::WouldBlock => Ok(0),
            Err(error) => Err(error).context("take tokens out of a fifo"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Adjust {
    Put(u32),
    /// A held token's job runs on until it ends, so only idle tokens come
    /// back.
    TakeIdle(u32),
    Keep,
}

fn adjust(granted: u32, tokens: Tokens) -> Adjust {
    if granted > tokens.circulating {
        return Adjust::Put(granted - tokens.circulating);
    }
    match (tokens.circulating - granted).min(tokens.idle) {
        0 => Adjust::Keep,
        beyond => Adjust::TakeIdle(beyond),
    }
}

#[derive(Debug)]
pub struct Jobserver {
    fifo: Fifo,
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    granted: u32,
    circulating: u32,
}

impl Jobserver {
    pub fn create() -> Result<Self> {
        Self::create_in(Path::new(FIFO_PARENT))
    }

    fn create_in(parent: &Path) -> Result<Self> {
        Ok(Self {
            fifo: Fifo::create_in(parent)?,
            state: Mutex::default(),
        })
    }

    pub fn environment(&self) -> [(&'static str, OsString); 2] {
        VARIABLES.map(|variable| (variable, self.fifo.flags()))
    }

    pub fn grant(&self, granted: u32) -> Result<Tokens> {
        let mut state = self.state();
        state.granted = granted;
        self.move_toward_grant(&mut state)
    }

    /// Takes back tokens beyond a smaller grant as they come back.
    pub fn follow(&self) -> Result<Tokens> {
        self.move_toward_grant(&mut self.state())
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        (self.state.lock()).unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn move_toward_grant(&self, state: &mut State) -> Result<Tokens> {
        match adjust(state.granted, self.tokens(state)?) {
            Adjust::Put(tokens) => {
                self.fifo.put(tokens)?;
                state.circulating += tokens;
            }
            Adjust::TakeIdle(tokens) => state.circulating -= self.fifo.take_at_most(tokens)?,
            Adjust::Keep => {}
        }
        self.tokens(state)
    }

    fn tokens(&self, state: &State) -> Result<Tokens> {
        let idle = self.fifo.idle()?;
        Ok(Tokens {
            circulating: state.circulating,
            idle: idle.min(state.circulating),
        })
    }
}

#[cfg(test)]
mod tests;
