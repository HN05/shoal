//! What an inspection of a workspace's removal holds, which shoal-spaces
//! reads from Git, and the processes it finds there.
use anyhow::Result;
use shoal_ids::execution_ids::ExecutionId;

use crate::process;
pub use shoal_protocol::removal::{
    BranchOutcome, NOTHING, RemovalCheck, RemovalResult, SpaceRemovalCheck, UnsavedWork,
};

#[cfg(test)]
mod tests;

/// Nothing runs for an idle restore until its update arrives, so it keeps the
/// workspace from no cleanup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdleRestore {
    pub execution: ExecutionId,
    pub wrapper: Option<u32>,
}

#[derive(Debug)]
pub struct Inspection {
    pub check: RemovalCheck,
    pub default_branch: Option<String>,
    pub idle_restores: Vec<IdleRestore>,
}

impl std::ops::Deref for Inspection {
    type Target = RemovalCheck;

    fn deref(&self) -> &RemovalCheck {
        &self.check
    }
}

impl std::ops::DerefMut for Inspection {
    fn deref_mut(&mut self) -> &mut RemovalCheck {
        &mut self.check
    }
}

impl Inspection {
    pub async fn load_directory_processes(
        &mut self,
        users: &process::DirectoryUsers,
    ) -> Result<()> {
        self.processes = users
            .activity_except(&self.workspace.path, &wrappers(&self.idle_restores))
            .await?;
        Ok(())
    }
}

pub fn wrappers(restores: &[IdleRestore]) -> Vec<u32> {
    restores
        .iter()
        .filter_map(|restore| restore.wrapper)
        .collect()
}

/// The first of the `status` lines that fit a [`RemovalCheck`], and how
/// many it leaves out.
pub fn changed_files_preview(status: &str) -> (Vec<String>, usize) {
    // Leave room for the rest of RemovalCheck in the 64 KiB protocol frame.
    const MAX_BYTES: usize = 16 * 1024;
    const MAX_ENTRIES: usize = 50;
    let mut files = Vec::new();
    let mut bytes = 0;
    let mut omitted = 0;
    for line in status.lines() {
        let encoded_len = serde_json::to_string(line)
            .expect("strings serialize")
            .len()
            + 1;
        if omitted > 0 || files.len() == MAX_ENTRIES || bytes + encoded_len > MAX_BYTES {
            omitted += 1;
        } else {
            bytes += encoded_len;
            files.push(line.to_owned());
        }
    }
    (files, omitted)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InspectionPolicy {
    GitOnly,
    IncludeDirectoryProcesses,
}
