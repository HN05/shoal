//! How a round crosses the hub link: its request and the home's answer
//! each go as a file, which the link streams whatever its size, so no
//! message carries file contents.
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Mutex, PoisonError};

use anyhow::{Context as _, Result, bail};
use serde::Serialize;
use serde::de::DeserializeOwned;
use shoal_daemon_base::callers::Caller;
use shoal_ids::member_ids::MemberId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_protocol::file_sync::{SyncAnswer, SyncRequest};
use shoal_protocol::protocol::{self, Body, Operation, Response, SpaceMethod};
use tokio::net::UnixStream;

use crate::daemon::Daemon;
use crate::frames::OperationGuard;
use crate::{Spaces, carried_commits::receive_file};

/// The answers the home delivered for rounds of this machine's replicas,
/// until each round takes its own.
#[derive(Default)]
pub(super) struct Answers(Mutex<HashMap<(WorktreeId, u64), Option<SyncAnswer>>>);

impl Answers {
    fn expect(&self, worktree: &WorktreeId, round: u64) -> Expected<'_> {
        let key = (worktree.clone(), round);
        self.lock().insert(key.clone(), None);
        Expected { answers: self, key }
    }

    fn deliver(&self, worktree: &WorktreeId, round: u64, answer: SyncAnswer) -> Result<()> {
        let mut answers = self.lock();
        let Some(slot) = answers.get_mut(&(worktree.clone(), round)) else {
            bail!("no round {round} of worktree {worktree} waits for an answer here");
        };
        *slot = Some(answer);
        Ok(())
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<(WorktreeId, u64), Option<SyncAnswer>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A round that waits for its answer; dropping it forgets the round.
struct Expected<'a> {
    answers: &'a Answers,
    key: (WorktreeId, u64),
}

impl Expected<'_> {
    fn take(&self) -> Option<SyncAnswer> {
        self.answers
            .lock()
            .get_mut(&self.key)
            .and_then(Option::take)
    }
}

impl Drop for Expected<'_> {
    fn drop(&mut self) {
        self.answers.lock().remove(&self.key);
    }
}

impl Spaces {
    /// Sends one round of this machine's replica of `worktree` to its home,
    /// which delivers its answer before it replies.
    pub(super) async fn send_round(
        &self,
        daemon: &dyn Daemon,
        (worktree, home): (&WorktreeId, &MemberId),
        request: &SyncRequest,
    ) -> Result<SyncAnswer> {
        let from = super::this_machine(daemon).await?;
        let home = crate::replicas::joined_machine(daemon, home).await?;
        let round = uuid::Uuid::new_v4().as_u64_pair().0;
        let expected = self.syncing.answers.expect(worktree, round);
        let file = encoded(request).await?;
        let sent = SpaceMethod::SyncWorktree {
            worktree: worktree.clone(),
            from,
            round,
        };
        let delivered =
            daemon
                .relay()
                .deliver_file(&home, Operation::Space(sent), Caller::root(), file.path());
        match delivered.await? {
            Body::Ok => {}
            body => return Err(body.unexpected("Ok")),
        }
        expected
            .take()
            .with_context(|| format!("the home of worktree {worktree} answered without its files"))
    }

    /// Answers the round `round` of `from`'s replica of `worktree`, whose
    /// request is the file `request`, by delivering the answer to `from`.
    pub async fn answer_sync_round(
        &self,
        daemon: &dyn Daemon,
        (worktree, from, round): (&WorktreeId, &MemberId, u64),
        request: &Path,
    ) -> Result<()> {
        let request: SyncRequest = decoded(request).await?;
        let answer = self.receive_sync_round(worktree, from, request).await?;
        let file = encoded(&answer).await?;
        let machine = crate::replicas::joined_machine(daemon, from).await?;
        let taken = SpaceMethod::TakeSyncAnswer {
            worktree: worktree.clone(),
            round,
        };
        let delivered = daemon.relay().deliver_file(
            &machine,
            Operation::Space(taken),
            Caller::root(),
            file.path(),
        );
        match delivered.await? {
            Body::Ok => Ok(()),
            body => Err(body.unexpected("Ok")),
        }
    }

    /// Keeps the answer in the file `answer` for the round `round` of this
    /// machine's replica of `worktree`, which waits for it.
    pub async fn take_sync_answer(
        &self,
        worktree: &WorktreeId,
        round: u64,
        answer: &Path,
    ) -> Result<()> {
        let answer = decoded(answer).await?;
        self.syncing.answers.deliver(worktree, round, answer)
    }

    /// Receives a round's request over `stream` and answers it there once
    /// its answer reached the replica.
    pub async fn receive_sync_round_file(
        &self,
        daemon: &dyn Daemon,
        stream: UnixStream,
        request_id: u64,
        round: (WorktreeId, MemberId, u64),
        guard: OperationGuard,
    ) -> Result<()> {
        let (worktree, from, round) = round;
        let answered = |file: &Path| {
            let file = file.to_owned();
            async move { (self.answer_sync_round(daemon, (&worktree, &from, round), &file)).await }
        };
        received(daemon, stream, request_id, guard, answered).await
    }

    /// Receives the home's answer to a round over `stream`.
    pub async fn receive_sync_answer_file(
        &self,
        daemon: &dyn Daemon,
        stream: UnixStream,
        request_id: u64,
        (worktree, round): (WorktreeId, u64),
        guard: OperationGuard,
    ) -> Result<()> {
        let taken = |file: &Path| {
            let file = file.to_owned();
            async move { self.take_sync_answer(&worktree, round, &file).await }
        };
        received(daemon, stream, request_id, guard, taken).await
    }
}

/// Asks for the file on `stream`, hands it to `handle`, and answers with
/// how that went.
async fn received<F: Future<Output = Result<()>>>(
    daemon: &dyn Daemon,
    mut stream: UnixStream,
    request_id: u64,
    guard: OperationGuard,
    handle: impl FnOnce(&Path) -> F,
) -> Result<()> {
    protocol::write(&mut stream, &Response::new(request_id, Body::Ok)).await?;
    let directory = tempfile::tempdir().context("create a directory for a sync round")?;
    let file = directory.path().join("round");
    let handled = match receive_file(&mut stream, &file).await {
        Ok(()) => handle(&file).await,
        Err(error) => Err(error),
    };
    let body = match handled {
        Ok(()) => Body::Ok,
        Err(error) => daemon.operations().failure(&error),
    };
    protocol::write(&mut stream, &Response::new(request_id, body)).await?;
    drop(guard);
    Ok(())
}

async fn encoded(value: &impl Serialize) -> Result<tempfile::NamedTempFile> {
    let bytes = rmp_serde::to_vec_named(value).context("encode a sync round")?;
    let file = tempfile::NamedTempFile::new().context("create a sync round's file")?;
    (tokio::fs::write(file.path(), bytes).await).context("write a sync round's file")?;
    Ok(file)
}

async fn decoded<T: DeserializeOwned>(file: &Path) -> Result<T> {
    let bytes = (tokio::fs::read(file).await).context("read a sync round's file")?;
    rmp_serde::from_slice(&bytes).context("decode a sync round")
}
