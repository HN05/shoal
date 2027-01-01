pub mod arguments;
mod resume;

pub use resume::{forget_resume, hand_over, resume_with};

use std::{ffi::OsString, path::PathBuf};

use crate::{fsutil::FileIdentity, process::executable::Invoked};
use shoal_protocol::connection::ProtocolMismatch;

#[derive(Clone)]
pub struct Executable {
    path: Option<PathBuf>,
    identity: Option<FileIdentity>,
}

impl Executable {
    /// A release copy takes the file the process it replaced was started
    /// through as it was then, so an upgrade during the replacement shows too.
    pub fn current() -> Self {
        if let Some(invoked) = crate::process::executable::inherited() {
            return Self::invoked(invoked);
        }
        match crate::process::executable::invoked_executable() {
            Ok(path) => Self::at(path),
            Err(_) => Self {
                path: None,
                identity: None,
            },
        }
    }

    pub(crate) fn invoked(invoked: &Invoked) -> Self {
        Self {
            path: Some(invoked.path.clone()),
            identity: invoked.identity,
        }
    }

    pub fn at(path: PathBuf) -> Self {
        let identity = FileIdentity::of(&path).ok();
        Self {
            path: Some(path),
            identity,
        }
    }

    fn replaced(&self) -> bool {
        let Some(path) = self.path.as_deref() else {
            return false;
        };
        match self.identity {
            Some(identity) => identity.replaced_at(path),
            None => FileIdentity::of(path).is_ok(),
        }
    }

    /// The installed path, even after an upgrade replaced the file there or
    /// when this process runs a release copy.
    pub(crate) fn path(&self) -> std::io::Result<PathBuf> {
        match &self.path {
            Some(path) => Ok(path.clone()),
            None => crate::process::executable::invoked_executable(),
        }
    }

    pub fn identity(&self) -> Option<FileIdentity> {
        self.identity
    }

    pub fn installed(&self) -> Option<&std::path::Path> {
        self.path.as_deref().filter(|_| self.replaced())
    }

    pub fn take_over(&self, arguments: impl FnOnce() -> Vec<OsString>) -> Option<anyhow::Error> {
        use std::{io::Write as _, os::unix::process::CommandExt as _};
        let path = self.path.as_ref().filter(|_| self.replaced())?;
        // The installed binary writes to the same output after this.
        let _ = std::io::stdout().flush();
        let error = std::process::Command::new(path).args(arguments()).exec();
        Some(anyhow::Error::new(error).context("continue with the installed shoal"))
    }

    pub fn resume_or(
        &self,
        error: anyhow::Error,
        arguments: impl FnOnce() -> Vec<OsString>,
    ) -> anyhow::Error {
        if !error.is::<ProtocolMismatch>() {
            return error;
        }
        self.take_over(arguments).unwrap_or(error)
    }
}

pub fn started() -> &'static Executable {
    pub(crate) static STARTED: std::sync::OnceLock<Executable> = std::sync::OnceLock::new();
    STARTED.get_or_init(Executable::current)
}

/// The binary is read while it is still the one at its path, so an upgrade
/// later shows as its replacement.
pub fn remember_started() {
    started();
}

#[cfg(test)]
pub(crate) mod tests;
