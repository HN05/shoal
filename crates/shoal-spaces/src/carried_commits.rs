use crate::Spaces;
use crate::daemon::Daemon;
use crate::fsutil::off_runtime;
use std::{io::Write as _, path::Path};

use anyhow::{Context as _, Result};
use shoal_protocol::{
    hub::Member,
    protocol::{self, Body, Operation, RepositoryMethod, Response},
};
use shoal_refs::CommitId;
use tokio::{io::AsyncReadExt as _, net::UnixStream};

use super::{frames::OperationGuard, scope::Caller};
use crate::model::Repository;

pub mod retention;
pub use retention::CarriedHolds;

const BUNDLE: &str = "carried.bundle";

const CHUNK: usize = 64 << 10;

impl Spaces {
    pub async fn carry_commit(
        &self,
        daemon: &dyn Daemon,
        machine: &Member,
        (repository, origin): (&Repository, &str),
        (commit, branch): (&CommitId, &str),
        caller: &Caller,
    ) -> Result<()> {
        let directory = tempfile::tempdir()?;
        let file = directory.path().join(BUNDLE);
        let bundled = (commit, branch);
        crate::git::clone_base::bundle_carried(&repository.path, &file, bundled).await?;
        let receive = RepositoryMethod::ReceiveCommits {
            origin: origin.to_owned(),
            commit: commit.clone(),
            branch: branch.to_owned(),
        };
        (self
            .send_bundle(daemon, machine, receive, &file, caller)
            .await)
            .with_context(|| {
                format!(
                    "machine {} could not take the commits of the base",
                    machine.name
                )
            })
    }

    /// Carries `commit` with what the origin's default branch lacks of its
    /// history.
    pub(crate) async fn carry_files(
        &self,
        daemon: &dyn Daemon,
        (machine, repository, origin): (&Member, &Repository, &str),
        commit: &CommitId,
        caller: &Caller,
    ) -> Result<()> {
        let lookup = crate::git::default_branch::DefaultBranchLookup::Cached;
        let branch = crate::git::default_branch::resolve(&repository.path, lookup).await?;
        let carried = (commit, branch.as_str());
        (self.carry_commit(daemon, machine, (repository, origin), carried, caller)).await
    }

    async fn send_bundle(
        &self,
        daemon: &dyn Daemon,
        machine: &Member,
        receive: RepositoryMethod,
        file: &Path,
        caller: &Caller,
    ) -> Result<()> {
        let operation = Operation::Repository(receive);
        daemon
            .relay()
            .deliver_file(machine, operation, caller, file)
            .await
            .map(drop)
    }

    pub async fn receive_commits(
        &self,
        daemon: &dyn Daemon,
        mut stream: UnixStream,
        request_id: u64,
        (repository, origin, commit, branch): (Repository, String, CommitId, String),
        guard: OperationGuard,
    ) -> Result<()> {
        protocol::write(&mut stream, &Response::new(request_id, Body::Ok)).await?;
        let held = (origin.as_str(), &commit);
        self.carried_holds.take(&repository.id, held).await;
        let carried = (&commit, branch.as_str());
        let body = match take_bundle(&mut stream, &repository.path, carried).await {
            Ok(()) => Body::Ok,
            Err(error) => {
                // The start that waits for it fails, so no launch comes.
                self.release_carried_hold(daemon, held).await;
                daemon.operations().failure(&error)
            }
        };
        protocol::write(&mut stream, &Response::new(request_id, body)).await?;
        drop(guard);
        Ok(())
    }
}

/// `file` must be a new file.
pub async fn receive_file(stream: &mut UnixStream, file: &Path) -> Result<()> {
    let path = file.to_owned();
    let mut output = off_runtime::run_io(move || std::fs::File::create(path)).await?;
    let mut chunk = vec![0; CHUNK];
    loop {
        let read = stream.read(&mut chunk).await?;
        if read == 0 {
            return Ok(());
        }
        let written = chunk[..read].to_vec();
        output = off_runtime::run_io(move || output.write_all(&written).map(|()| output)).await?;
    }
}

async fn take_bundle(
    stream: &mut UnixStream,
    repo: &Path,
    carried: (&CommitId, &str),
) -> Result<()> {
    let directory = tempfile::tempdir()?;
    let file = directory.path().join(BUNDLE);
    receive_file(stream, &file).await?;
    crate::git::clone_base::fetch_carried(repo, &file, carried).await
}
