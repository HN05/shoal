use std::path::{Path, PathBuf};

use anyhow::{Result, ensure};

use shoal_ids::space_ids::SpaceId;
pub(crate) use shoal_protocol::paths::DEFAULT_STATE;
pub use shoal_protocol::paths::{Paths, SESSION_LOG, config_home};

use crate::env::Environment;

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

    fn hook_reports(&self) -> PathBuf {
        self.state().join("hook-reports")
    }

    fn recent_workspaces(&self) -> PathBuf {
        self.state().join("recent-workspaces.json")
    }

    fn releases(&self) -> PathBuf {
        self.state().join("releases")
    }

    /// The release a hub's rollout staged here, which the machine installs
    /// once the hub switches to it.
    fn staged_release(&self) -> PathBuf {
        self.state().join("staged-release")
    }

    fn source_clones(&self) -> PathBuf {
        self.state().join("sources")
    }

    fn skill_edits(&self) -> PathBuf {
        self.state().join("skill-edits")
    }

    fn refused_requests(&self) -> PathBuf {
        self.state().join("refused-requests")
    }

    /// It keeps the name it had when only workspaces had one.
    fn spaces_state(&self) -> PathBuf {
        self.state().join("workspaces")
    }

    fn space_state(&self, space_id: &SpaceId) -> PathBuf {
        self.spaces_state().join(space_id)
    }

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

pub trait PathsExt: Sized {
    fn of_command(env: &Environment, state: Option<PathBuf>) -> Result<Self>;

    fn command_state_dir(env: &Environment, state: Option<PathBuf>) -> Result<PathBuf>;

    fn push_gate_directory(&self) -> std::io::Result<tempfile::TempDir>;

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

/// The user's home comes from the password database, so a temporary `HOME`
/// neither hides nor imitates it.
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
