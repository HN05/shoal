//! A build's make jobserver over a fifo, which GNU make, cargo, rustc,
//! ninja and GCC's LTO follow. `docs/design/queue.md` says under
//! Concurrency how Shoal sets its tokens.
use std::{
    ffi::OsString,
    io::ErrorKind,
    os::fd::{AsRawFd, BorrowedFd, OwnedFd},
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    sync::Mutex,
};

use anyhow::{Context, Result};
use rustix::fs::{Mode, OFlags};
pub use shoal_protocol::runs::Tokens;

mod flags;
pub use flags::fifo_flags;

/// Make writes this byte; clients give back the byte they read.
const TOKEN: u8 = b'+';

const FIFO_PARENT: &str = "/tmp";

#[derive(Debug)]
struct Fifo {
    place: Place,
    /// Non-blocking, so taking tokens back never waits for one.
    own: OwnedFd,
    /// Blocking, as clients read it, and passed to the command alone. Make
    /// before 4.4 knows no `fifo:` jobserver, so clients get a descriptor.
    for_clients: OwnedFd,
}

/// Where a fifo lives, which goes with it.
#[derive(Debug)]
enum Place {
    /// A directory of its own, which goes with the fifo in it.
    Directory { dir: tempfile::TempDir },
    /// A path its clients name.
    Path(PathBuf),
}

impl Place {
    fn path(&self) -> PathBuf {
        match self {
            Place::Directory { dir } => dir.path().join("fifo"),
            Place::Path(path) => path.clone(),
        }
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        if let Self::Path(path) = self {
            let _ = std::fs::remove_file(path);
        }
    }
}

impl Fifo {
    fn create_in(parent: &Path) -> Result<Self> {
        std::fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
        let dir = tempfile::Builder::new()
            .prefix("jobserver-")
            .tempdir_in(parent)
            .with_context(|| format!("create a directory in {}", parent.display()))?;
        Self::create(Place::Directory { dir })
    }

    /// A fifo at `path`, in place of whatever a wrapper that died left there.
    fn create_at(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("create {}", parent.display()))?;
        }
        match std::fs::remove_file(path) {
            Err(error) if error.kind() != ErrorKind::NotFound => {
                return Err(error).with_context(|| format!("remove {}", path.display()));
            }
            _ => {}
        }
        Self::create(Place::Path(path.to_owned()))
    }

    fn create(place: Place) -> Result<Self> {
        let path = place.path();
        make_fifo(&path).with_context(|| format!("create the fifo {}", path.display()))?;
        // Read-write, so no open blocks and no read sees the fifo's end.
        let open = |flags: OFlags| {
            rustix::fs::open(&path, OFlags::RDWR | OFlags::CLOEXEC | flags, Mode::empty())
                .with_context(|| format!("open the fifo {}", path.display()))
        };
        Ok(Self {
            place,
            own: open(OFlags::NONBLOCK)?,
            for_clients: open(OFlags::empty())?,
        })
    }

    fn put(&self, tokens: u32) -> Result<()> {
        let bytes = vec![TOKEN; tokens as usize];
        let mut written = 0;
        while written < bytes.len() {
            written += rustix::io::write(&self.own, &bytes[written..])
                .context("put tokens into a fifo")?;
        }
        Ok(())
    }

    fn take_at_most(&self, tokens: u32) -> Result<u32> {
        let mut bytes = vec![0; tokens as usize];
        match rustix::io::read(&self.own, &mut bytes) {
            Ok(read) => Ok(u32::try_from(read).unwrap_or(u32::MAX)),
            Err(error) if std::io::Error::from(error).kind() == ErrorKind::WouldBlock => Ok(0),
            Err(error) => Err(error).context("take tokens out of a fifo"),
        }
    }
}

fn make_fifo(path: &Path) -> std::io::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(path.as_os_str().as_bytes())?;
    // SAFETY: `path` is a valid C string that outlives the call.
    match unsafe { libc::mkfifo(path.as_ptr(), 0o600) } {
        0 => Ok(()),
        _ => Err(std::io::Error::last_os_error()),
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

    /// A jobserver whose clients reach its fifo at `path` alone, as
    /// [`fifo_flags`] names it. The fifo goes with the jobserver.
    pub fn at(path: &Path) -> Result<Self> {
        Ok(Self {
            fifo: Fifo::create_at(path)?,
            state: Mutex::default(),
        })
    }

    /// Keeps what `inherited` gives each variable but its job options.
    pub fn environment(
        &self,
        command: &std::process::Command,
        inherited: impl Fn(&str) -> Option<OsString>,
    ) -> [(&'static str, OsString); 3] {
        flags::environment(
            command,
            &self.fifo.place.path(),
            self.fifo.for_clients.as_raw_fd(),
            inherited,
        )
    }

    /// Hands the command its descriptor on the fifo, which no other child
    /// of this process inherits.
    pub fn pass_to(&self, command: &mut std::process::Command) {
        let fd = self.fifo.for_clients.as_raw_fd();
        // SAFETY: fcntl is async-signal-safe, and the closure allocates
        // nothing; the descriptor lives until the jobserver drops, after
        // the command started.
        unsafe {
            command.pre_exec(move || {
                let fd = BorrowedFd::borrow_raw(fd);
                Ok(rustix::io::fcntl_setfd(fd, rustix::io::FdFlags::empty())?)
            });
        }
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

    /// Counts the idle tokens by taking them all, since macOS counts no
    /// bytes in a fifo, then puts back those the grant keeps.
    fn move_toward_grant(&self, state: &mut State) -> Result<Tokens> {
        let idle = self.fifo.take_at_most(state.circulating)?;
        let tokens = Tokens {
            granted: state.granted,
            circulating: state.circulating,
            idle,
        };
        let idle = match adjust(state.granted, tokens) {
            Adjust::Put(added) => {
                state.circulating += added;
                idle + added
            }
            Adjust::TakeIdle(taken) => {
                state.circulating -= taken;
                idle - taken
            }
            Adjust::Keep => idle,
        };
        self.fifo.put(idle)?;
        Ok(Tokens {
            circulating: state.circulating,
            idle,
            ..tokens
        })
    }
}

#[cfg(test)]
mod tests;
