//! Locations of Shoal's per-user state, where apps find the daemon's socket.
#[cfg(unix)]
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Result, ensure};

use crate::env::Environment;

pub const DEFAULT_STATE: &str = ".local/state/shoal";

/// The extension of a detached session's log, beside its other files.
pub const SESSION_LOG: &str = "log";

/// macOS limits `sun_path`; it is the more restrictive supported platform.
const MAX_SOCKET_PATH_LEN: usize = 104;

#[derive(Debug, Clone)]
pub struct Paths {
    pub home: PathBuf,
    /// The directory of the user's config files, as [`config_home`] gives it.
    pub config_home: PathBuf,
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
            config_home: home.join(".config"),
            home,
            state,
            socket,
        }
    }

    /// The paths under `HOME` in `env`, the environment the process
    /// inherited, with the state directory `state` when given.
    pub fn new(env: &Environment, state: Option<PathBuf>) -> Result<Self> {
        let home = env.home()?;
        let state = Self::state_dir(env, state)?;
        let socket = state.join("daemon.sock");
        ensure!(
            socket.as_os_str().len() < MAX_SOCKET_PATH_LEN,
            "socket path is too long: {}; use a shorter --state-dir",
            socket.display()
        );
        Ok(Self {
            config_home: config_home(env, &home),
            home,
            state,
            socket,
        })
    }

    /// The state directory `new` selects, without requiring a usable socket path.
    pub fn state_dir(env: &Environment, state: Option<PathBuf>) -> Result<PathBuf> {
        let home = env.home()?;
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
        use anyhow::Context as _;
        use std::os::unix::fs::PermissionsExt as _;
        fs::create_dir_all(&self.state).context("create state directory")?;
        fs::set_permissions(&self.state, fs::Permissions::from_mode(0o700))?;
        Ok(())
    }
}

/// The directory of the user config files under `home`: `XDG_CONFIG_HOME`
/// in `env`, the environment the process inherited, where it is absolute
/// and `home` is the one its `HOME` names, else `.config` there. Another
/// home, such as a test's temporary one, keeps its config under its own
/// `.config`.
pub fn config_home(env: &Environment, home: &Path) -> PathBuf {
    let own_home = env.home().is_ok_and(|own| own == home);
    (env.var_os("XDG_CONFIG_HOME").filter(|_| own_home))
        .map(PathBuf::from)
        .filter(|config| config.is_absolute())
        .unwrap_or_else(|| home.join(".config"))
}

#[cfg(test)]
mod tests;
