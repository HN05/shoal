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

/// Make reads the first, cargo the second before it.
const VARIABLES: [&str; 2] = ["MAKEFLAGS", "CARGO_MAKEFLAGS"];

/// Make writes this byte; clients give back the byte they read.
const TOKEN: u8 = b'+';

const FIFO_PARENT: &str = "/tmp";

#[derive(Debug)]
struct Fifo {
    _place: Place,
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
    Directory { _removed: tempfile::TempDir },
    /// A path its clients name.
    Path(PathBuf),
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
        let path = dir.path().join("fifo");
        Self::create(&path, Place::Directory { _removed: dir })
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
        Self::create(path, Place::Path(path.to_owned()))
    }

    fn create(path: &Path, place: Place) -> Result<Self> {
        make_fifo(path).with_context(|| format!("create the fifo {}", path.display()))?;
        // Read-write, so no open blocks and no read sees the fifo's end.
        let open = |flags: OFlags| {
            rustix::fs::open(path, OFlags::RDWR | OFlags::CLOEXEC | flags, Mode::empty())
                .with_context(|| format!("open the fifo {}", path.display()))
        };
        Ok(Self {
            _place: place,
            own: open(OFlags::NONBLOCK)?,
            for_clients: open(OFlags::empty())?,
        })
    }

    /// Make 3.81 reads `--jobserver-fds`, later tools `--jobserver-auth`.
    fn flags(&self) -> String {
        let fd = self.for_clients.as_raw_fd();
        format!("-j --jobserver-fds={fd},{fd} --jobserver-auth={fd},{fd}")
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

/// Make reads a first word without a dash as single-letter flags, such as
/// `n`, and variable assignments after `--`, whose values may hold
/// anything, so the jobserver's flags go after the first word and before
/// the assignments.
fn with_jobserver(inherited: Option<&str>, jobserver: &str) -> String {
    let inherited = inherited.unwrap_or_default();
    let (flags, assignments) = match inherited.find(" -- ") {
        Some(at) => inherited.split_at(at + 1),
        None if inherited.starts_with("-- ") => ("", inherited),
        None => (inherited, ""),
    };
    let mut kept: Vec<&str> = (make_words(flags).into_iter())
        .filter(|word| !sets_jobs(word))
        .collect();
    kept.push(jobserver);
    kept.extend((!assignments.is_empty()).then_some(assignments));
    kept.join(" ")
}

/// Make escapes whitespace within a word with a backslash.
fn make_words(flags: &str) -> Vec<&str> {
    let mut words = Vec::new();
    let (mut start, mut escaped) = (None, false);
    for (at, character) in flags.char_indices() {
        match (character.is_whitespace() && !escaped, start) {
            (true, Some(from)) => {
                words.push(&flags[from..at]);
                start = None;
            }
            (true, None) => {}
            (false, None) => start = Some(at),
            (false, Some(_)) => {}
        }
        escaped = character == '\\' && !escaped;
    }
    words.extend(start.map(|from| &flags[from..]));
    words
}

fn sets_jobs(word: &str) -> bool {
    let numbered = |rest: &str| rest.is_empty() || rest.chars().all(|c| c.is_ascii_digit());
    word.strip_prefix("-j").is_some_and(numbered)
        || word == "--jobs"
        || word.starts_with("--jobs=")
        || word.starts_with("--jobserver-auth=")
        || word.starts_with("--jobserver-fds=")
}

/// The flags that name the fifo at `path` to a client that inherits no
/// descriptor on it, none where clients cannot read the path: they split
/// the flags at whitespace. Cargo, rustc, make 4.4 and ninja 1.13 read
/// them; make 4.3 fails on them.
pub fn fifo_flags(path: &Path) -> Option<String> {
    let path = path.to_str()?;
    let readable = !path.is_empty() && !path.contains(char::is_whitespace);
    readable.then(|| format!("-j --jobserver-auth=fifo:{path}"))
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
        inherited: impl Fn(&str) -> Option<OsString>,
    ) -> [(&'static str, OsString); 2] {
        VARIABLES.map(|variable| {
            let kept = inherited(variable).map(|flags| flags.to_string_lossy().into_owned());
            (
                variable,
                with_jobserver(kept.as_deref(), &self.fifo.flags()).into(),
            )
        })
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
