//! The state directory of this build of the `shoal` command. A development
//! build leaves the user's own state directory, whose daemon serves every
//! running agent, to the installed Shoal, as it leaves the user's other files;
//! apps reach that daemon whatever their build.
use std::path::{Path, PathBuf};

use anyhow::{Result, ensure};

use shoal_ids::space_ids::SpaceId;
pub(crate) use shoal_protocol::paths::DEFAULT_STATE;
pub use shoal_protocol::paths::{Paths, SESSION_LOG, config_home};

use crate::env::Environment;

/// The files and directories the daemon and the `shoal` command keep in the
/// state directory, which apps never read.
pub trait StateFiles {
    fn state(&self) -> &Path;

    /// Lock held by the running daemon; never unlinked so waiters share one inode.
    fn daemon_lock(&self) -> PathBuf {
        self.state().join("daemon.lock")
    }

    fn daemon_log(&self) -> PathBuf {
        self.state().join("daemon.log")
    }

    fn database(&self) -> PathBuf {
        self.state().join("state.db")
    }

    /// The reports agents' hooks keep while they send them, in a directory
    /// per space, where those the daemon did not receive stay for it to find.
    fn hook_reports(&self) -> PathBuf {
        self.state().join("hook-reports")
    }

    /// The workspaces each command last acted on, which `-` selects from.
    fn recent_workspaces(&self) -> PathBuf {
        self.state().join("recent-workspaces.json")
    }

    /// The copies of Shoal's release that execution wrappers run from, kept
    /// while one runs from them.
    fn releases(&self) -> PathBuf {
        self.state().join("releases")
    }

    /// The clones of the content sources' repositories, one per source,
    /// named by the source.
    fn source_clones(&self) -> PathBuf {
        self.state().join("sources")
    }

    /// The requests proxies kept after a limit refused them, which the
    /// daemon sends again to probe the limit: a directory per execution.
    fn refused_requests(&self) -> PathBuf {
        self.state().join("refused-requests")
    }

    /// The directory of each space's [`Self::space_state`], named by its ID.
    /// It keeps the name it had when only workspaces had one.
    fn spaces_state(&self) -> PathBuf {
        self.state().join("workspaces")
    }

    /// Run data Shoal keeps for one space, a workspace or a chat, such as
    /// its agents' recovery records and detached session logs; deleted with
    /// the space's record.
    fn space_state(&self, space_id: &SpaceId) -> PathBuf {
        self.spaces_state().join(space_id)
    }

    /// What the viewer of the space's demo `demo` writes to its standard
    /// error, kept from its latest start, so it outlives the daemon that
    /// started it.
    fn viewer_log(&self, space_id: &SpaceId, demo: &str) -> PathBuf {
        self.space_state(space_id)
            .join("viewers")
            .join(format!("{demo}.log"))
    }
}

impl StateFiles for Paths {
    fn state(&self) -> &Path {
        &self.state
    }
}

/// Operations on the client type [`Paths`] that only the `shoal` command uses.
pub trait PathsExt: Sized {
    /// [`Paths::new`] for this build, refusing the user's state directory
    /// in a development build.
    fn of_command(env: &Environment, state: Option<PathBuf>) -> Result<Self>;

    /// [`Paths::state_dir`] for this build, as [`Self::of_command`] refuses it.
    fn command_state_dir(env: &Environment, state: Option<PathBuf>) -> Result<PathBuf>;

    /// The push helper's launcher, held for one launch or seed build.
    fn push_gate_directory(&self) -> std::io::Result<tempfile::TempDir>;

    /// Secret tool launchers, held for one tracked agent launch.
    fn secret_tools_directory(&self) -> std::io::Result<tempfile::TempDir>;
}

impl PathsExt for Paths {
    fn of_command(env: &Environment, state: Option<PathBuf>) -> Result<Self> {
        let paths = Self::new(env, state)?;
        refuse_user_state(&paths.state)?;
        Ok(paths)
    }

    fn command_state_dir(env: &Environment, state: Option<PathBuf>) -> Result<PathBuf> {
        let state = Self::state_dir(env, state)?;
        refuse_user_state(&state)?;
        Ok(state)
    }

    fn push_gate_directory(&self) -> std::io::Result<tempfile::TempDir> {
        tempfile::Builder::new()
            .prefix("push-gate-")
            .tempdir_in(&self.state)
    }

    fn secret_tools_directory(&self) -> std::io::Result<tempfile::TempDir> {
        tempfile::Builder::new()
            .prefix("secret-tools-")
            .tempdir_in(&self.state)
    }
}

/// Refuse the user's state directory in a development build. The user's home
/// comes from the password database, so a temporary `HOME` neither hides nor
/// imitates it.
fn refuse_user_state(state: &Path) -> Result<()> {
    if crate::build::changes_user_files() {
        return Ok(());
    }
    let Some(home) = crate::fsutil::home::account_home() else {
        return Ok(());
    };
    let user = home.join(DEFAULT_STATE);
    ensure!(
        !crate::fsutil::same_directory(state, &user),
        "a development build does not use the user's state directory {}; pass --state-dir with a temporary directory, or set {}=1 to use it",
        user.display(),
        shoal_protocol::env::DEV_USER_FILES
    );
    Ok(())
}

#[cfg(test)]
mod tests;
