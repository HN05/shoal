//! The package goes into `shoal --json restore --from -` there, so the other
//! side stays a plain command.
use std::{path::Path, process::Stdio};

use anyhow::{Context as _, Result, ensure};

use crate::client::output::{
    error::{CommandError, ErrorDetail},
    restore::Reopened,
};
use crate::protocol::ErrorCode;
use shoal_core::transfer::{Arrived, SshDestination};

/// A remote shell's exit status when it cannot find the command.
const NOT_FOUND: i32 = 127;
/// `ssh`'s exit status when it cannot connect or authenticate.
const SSH_FAILED: i32 = 255;

pub(super) struct Remote<'a> {
    destination: &'a SshDestination,
}

pub(super) enum ImportFailure {
    /// The import's `not_imported` error says that machine has nothing of the
    /// space.
    Refused(anyhow::Error),
    /// The import may have recorded the space there, as when setup there failed
    /// after the import, the connection failed or dropped or its report cannot
    /// be read.
    Unknown(anyhow::Error),
}

impl<'a> Remote<'a> {
    pub(super) fn new(destination: &'a SshDestination) -> Self {
        Self { destination }
    }

    pub(super) fn host(&self) -> &str {
        &self.destination.host
    }

    /// Refuses a machine `ssh` cannot reach without a prompt, or whose Shoal
    /// does not answer.
    pub(super) async fn check(&self) -> Result<()> {
        let output = self
            .command(&["repo", "ls"])
            .stdin(Stdio::null())
            .output()
            .await
            .context("run ssh")?;
        let hint = match output.status.code() {
            Some(NOT_FOUND) => ". Use --shoal <path> if the remote executable is missing from PATH",
            Some(SSH_FAILED) => {
                ". Check that the daemon can connect to the host over SSH without an interactive prompt"
            }
            _ => "",
        };
        ensure!(
            output.status.success(),
            "cannot reach Shoal on {} over SSH. Nothing was removed. SSH reported: {}{hint}",
            self.host(),
            error_message(&output)
        );
        Ok(())
    }

    pub(super) async fn import(&self, file: &Path) -> Result<Arrived, ImportFailure> {
        let mut args = vec!["restore", "--from", "-"];
        if !self.destination.resume {
            args.push("--no-resume");
        }
        let input =
            std::fs::File::open(file).map_err(|error| ImportFailure::Refused(error.into()))?;
        let output = self
            .command(&args)
            .stdin(input)
            .output()
            .await
            .context("run ssh")
            .map_err(ImportFailure::Refused)?;
        if !output.status.success() {
            let failed = format!(
                "the import on {} failed: {}",
                self.host(),
                error_message(&output)
            );
            let nothing_recorded = reported_error(&output)
                .is_some_and(|error| error.code == ErrorCode::NotImported.to_string());
            return Err(match nothing_recorded {
                true => ImportFailure::Refused(anyhow::anyhow!(failed)),
                false => ImportFailure::Unknown(anyhow::anyhow!(failed)),
            });
        }
        let imported: Reopened = serde_json::from_slice(&output.stdout)
            .context("read the import's report")
            .map_err(ImportFailure::Unknown)?;
        Ok(Arrived {
            space: imported.space,
            queued: (imported.queued.map(|queued| queued.queued)).unwrap_or_default(),
            taken_over: None,
        })
    }

    /// Quoted for the remote shell, which ssh hands the joined command.
    fn command(&self, args: &[&str]) -> tokio::process::Command {
        let shoal = self.destination.shoal.as_deref().unwrap_or("shoal");
        let mut words = vec![shoal, "--json"];
        words.extend(args);
        let mut command = tokio::process::Command::new("ssh");
        shoal_core::env::hand_down(command.as_std_mut());
        command
            .args(["-o", "BatchMode=yes", "--"])
            .arg(self.host())
            .arg(crate::shell::quote(&words))
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        command
    }
}

impl From<ImportFailure> for anyhow::Error {
    fn from(failure: ImportFailure) -> Self {
        match failure {
            ImportFailure::Refused(error) | ImportFailure::Unknown(error) => error,
        }
    }
}

/// None when ssh or the remote shell failed.
fn reported_error(output: &std::process::Output) -> Option<ErrorDetail> {
    let stderr = String::from_utf8_lossy(&output.stderr);
    stderr.lines().rev().find_map(|line| {
        let failed: CommandError = serde_json::from_str(line).ok()?;
        Some(failed.error)
    })
}

fn error_message(output: &std::process::Output) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr);
    match reported_error(output) {
        Some(error) => error.message.trim().to_owned(),
        None if stderr.trim().is_empty() => output.status.to_string(),
        None => stderr.trim().to_owned(),
    }
}
