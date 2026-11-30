//! Locations of Shoal's per-user state, where apps find the daemon's socket.
#[cfg(unix)]
use std::fs;
use std::path::PathBuf;

use anyhow::{Context, Result, ensure};

pub const DEFAULT_STATE: &str = ".local/state/shoal";

/// The extension of a detached session's log, beside its other files.
pub const SESSION_LOG: &str = "log";

/// macOS limits `sun_path`; it is the more restrictive supported platform.
const MAX_SOCKET_PATH_LEN: usize = 104;

#[derive(Debug, Clone)]
pub struct Paths {
    pub home: PathBuf,
    pub state: PathBuf,
    pub socket: PathBuf,
}

impl Paths {
    #[cfg(any(test, feature = "test-support"))]
    pub fn for_test(root: impl AsRef<std::path::Path>) -> Self {
        let home = root.as_ref().to_path_buf();
        let state = home.join("state");
        let socket = state.join("daemon.sock");
        Self {
            home,
            state,
            socket,
        }
    }

    pub fn new(state: Option<PathBuf>) -> Result<Self> {
        let home = home_dir()?;
        let state = Self::state_dir(state)?;
        let socket = state.join("daemon.sock");
        ensure!(
            socket.as_os_str().len() < MAX_SOCKET_PATH_LEN,
            "socket path is too long: {}; use a shorter --state-dir",
            socket.display()
        );
        Ok(Self {
            home,
            state,
            socket,
        })
    }

    /// The state directory `new` selects, without requiring a usable socket path.
    pub fn state_dir(state: Option<PathBuf>) -> Result<PathBuf> {
        let home = home_dir()?;
        ensure!(home.is_absolute(), "HOME must be an absolute path");
        let state = state.unwrap_or_else(|| home.join(DEFAULT_STATE));
        Ok(if state.is_absolute() {
            state
        } else {
            std::env::current_dir()?.join(state)
        })
    }

    /// The directory of the packages being delivered from here to another
    /// machine, each until its move ends.
    pub fn move_packages(&self) -> PathBuf {
        self.state.join("moves")
    }

    #[cfg(unix)]
    pub fn prepare(&self) -> Result<()> {
        use std::os::unix::fs::PermissionsExt as _;
        fs::create_dir_all(&self.state).context("create state directory")?;
        fs::set_permissions(&self.state, fs::Permissions::from_mode(0o700))?;
        Ok(())
    }
}

/// `HOME`, which every Shoal path starts from.
pub fn home_dir() -> Result<PathBuf> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .context("HOME is not set")
}
