//! The recorded intent of a repository directory move: an operation of
//! the repositories' operations table, recorded before the directory
//! moves, switched once the records name its destination, and finished or
//! rolled back from what is on disk.
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail, ensure};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_core::fsutil::off_runtime;
use shoal_daemon_base::{
    claims::{Claim, ClaimId},
    log,
    ownership::{
        directory_identity, has_directory_identity,
        paths::{is_real_directory, real_directory_identity},
    },
};
use shoal_git as git;
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{
    model::{Repository, Workspace},
    state::{RepositoryOperationKind, WorkspaceState},
};
use shoal_store::operation_kinds;
use shoal_store::operations::OperationId;
use shoal_store::repositories::RepositoryState;
use shoal_store::transitions::Transition;
use shoal_store::{self as store, Read, State, Write};

use super::Running;
use super::decide::{self, Change, Decision, Effect, Event, Found, Next};
use super::steps::{MoveState, MoveSteps};
use crate::operations::{RepositoryOperation, RepositoryOperationRecord, RepositoryOperations};
use crate::{Repositories, daemon::Daemon, daemon::Records};

/// What a repository directory's move records before the directory moves.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MoveRecord {
    pub source: PathBuf,
    pub destination: PathBuf,
    /// The source directory's identity, which a rename carries to the
    /// destination.
    pub source_id: String,
    /// The identity of the reserved, empty destination.
    pub destination_id: String,
    /// The state each workspace of the repository returns to.
    pub states: BTreeMap<SpaceId, WorkspaceState>,
}

/// A repository's move as its operation records it.
struct Move {
    id: OperationId,
    repository: RepositoryId,
    state: MoveState,
    record: MoveRecord,
}

impl Move {
    /// Refuses a state the kind lacks, and a record of another kind.
    fn read(operation: &RepositoryOperationRecord) -> Result<Self> {
        let state = operation.state()?;
        let id = operation.id;
        match &operation.record {
            RepositoryOperation::Move(record) => Ok(Self {
                id,
                repository: operation.subject.clone(),
                state,
                record: record.clone(),
            }),
            other => bail!("the record of the move {id} is a {}'s", other.kind()),
        }
    }
}

/// The repository's move, while it runs.
fn recorded(state: &State, id: &RepositoryId) -> Result<Option<Move>> {
    let operations = operation_kinds::of_subject::<RepositoryOperations>(state, id);
    (operations.into_iter())
        .find(|operation| operation.kind == RepositoryOperationKind::Move)
        .map(Move::read)
        .transpose()
}

/// The directories repository moves reserved, which a failed move deletes.
pub fn destinations(state: &State) -> Result<Vec<PathBuf>> {
    let kind = RepositoryOperationKind::Move;
    let moves = operation_kinds::of_kind::<RepositoryOperations>(state, kind);
    (moves.into_iter())
        .map(|operation| Ok(Move::read(operation)?.record.destination))
        .collect()
}

impl Repositories {
    /// The repositories whose moves were recorded and have yet to finish.
    pub(super) fn pending_moves(&self) -> Vec<RepositoryId> {
        let state = self.store.state();
        let kind = RepositoryOperationKind::Move;
        let moves = operation_kinds::of_kind::<RepositoryOperations>(&state, kind);
        (moves.into_iter())
            .map(|operation| operation.subject.clone())
            .collect()
    }

    /// Refuse a repository whose records show it in use, as
    /// [`movable_records`] does.
    pub(super) async fn movable_states(&self, id: &RepositoryId, running: Running) -> Result<()> {
        let (id, records) = (id.to_owned(), self.records.clone());
        self.store
            .read(move |db| movable_records(db, &*records, &id, running).map(drop))
            .await
    }

    /// Reserve every workspace of the repository and record the move under
    /// `registry`, unless something started using the repository since it
    /// was checked.
    pub(crate) async fn record_move(
        &self,
        id: &RepositoryId,
        source: &Path,
        destination: &Path,
        registry: &Claim,
    ) -> Result<()> {
        let (id, records) = (id.to_owned(), self.records.clone());
        let source_id =
            real_directory_identity(source)?.context("repository directory is missing")?;
        let destination_id = directory_identity(destination)?;
        // The records keep paths as text.
        utf8(source)?;
        utf8(destination)?;
        let (source, destination) = (source.to_owned(), destination.to_owned());
        let claim = registry.id();
        self.store
            .write(move |tx| {
                let states = movable_records(&tx.read(), &*records, &id, Running::Refused)?;
                // A workspace recorded there since the reservation would be
                // deleted with the destination if the move failed.
                store::ensure_path_unrecorded(&tx.state(), &destination)
                    .context("a workspace was placed where the repository directory would move")?;
                let record = MoveRecord {
                    source,
                    destination,
                    source_id,
                    destination_id,
                    states,
                };
                crate::records::stand(tx, &id, RepositoryState::Moving)?;
                let kind = RepositoryOperationKind::Move;
                let operation = RepositoryOperations::start(
                    tx,
                    &id,
                    kind,
                    MoveState::Moving,
                    RepositoryOperation::Move(record),
                );
                RepositoryOperations::claim(tx, operation, claim.into())?;
                records.spaces().reconcile_workspaces(tx, &id)
            })
            .await
    }

    /// Record that the directory reached its destination, which points
    /// every record inside it there.
    pub(crate) async fn switch_move(&self, id: &RepositoryId, registry: &Claim) -> Result<()> {
        self.advance(id, Event::Moved, registry).await.map(drop)
    }

    /// Roll back a move that did not complete, or finish one whose directory
    /// reached its destination, from what its directories hold. Only
    /// directories with their recorded identity are deleted. Callers hold
    /// the repository's Git gate and `registry`.
    pub(super) async fn finish_move(
        &self,
        daemon: &dyn Daemon,
        id: &RepositoryId,
        registry: &Claim,
    ) -> Result<()> {
        let Some(moving) = recorded(&self.store.state(), id)? else {
            return Ok(());
        };
        let holding = off_runtime::run(move || found(&moving.record)).await?;
        let Some((decision, moving)) = self.advance(id, Event::Found(holding), registry).await?
        else {
            return Ok(());
        };
        let Some(effect) = decision.effect else {
            return Ok(());
        };
        self.carry_out(daemon, effect, &moving).await?;
        self.advance(id, Event::StepEnded, registry).await.map(drop)
    }

    /// Carry out the step `effect` of `moving`, which its state records.
    async fn carry_out(&self, daemon: &dyn Daemon, effect: Effect, moving: &Move) -> Result<()> {
        match effect {
            Effect::RemoveDestination => {
                let (state, record) = (moving.state, moving.record.clone());
                off_runtime::run(move || {
                    ensure_still_due(state, &record, effect)?;
                    remove_recorded(&record.destination, &record.destination_id)
                })
                .await
            }
            Effect::Settle => self.settle(daemon, moving).await,
        }
    }

    /// Decides how `event` changes the repository's move and records what
    /// the decision changed under `registry`, returning the decision with
    /// the move in the state it moved to, or none without a move.
    async fn advance(
        &self,
        id: &RepositoryId,
        event: Event,
        registry: &Claim,
    ) -> Result<Option<(Decision, Move)>> {
        let (id, records, claim) = (id.to_owned(), self.records.clone(), registry.id());
        self.store
            .write(move |tx| {
                let Some(moving) = recorded(&tx.state(), &id)? else {
                    return Ok(None);
                };
                let decision = decide::decide(moving.state, &moving.record, &event)?;
                apply(tx, &*records, &moving, &decision, claim)?;
                let state = match decision.next {
                    Next::Move(to) => to,
                    Next::Stay | Next::Finish => moving.state,
                };
                Ok(Some((decision, Move { state, ..moving })))
            })
            .await
    }

    /// Delete the source, a copy's original first, then repair the
    /// worktrees' links and carry the agents' trust over.
    async fn settle(&self, daemon: &dyn Daemon, moving: &Move) -> Result<()> {
        // A copy's original goes first: copied worktrees' Git links still
        // resolve to it, and repair reconnects them only once it is gone.
        let (state, record) = (moving.state, moving.record.clone());
        off_runtime::run(move || {
            ensure_still_due(state, &record, Effect::Settle)?;
            remove_recorded(&record.source, &record.source_id)
        })
        .await?;
        self.reconnect_worktrees(daemon, &moving.repository).await?;
        // Before the move finishes, so a daemon that stops meanwhile
        // carries the entries when it finishes the move again.
        self.move_agent_trust(daemon, moving).await;
        Ok(())
    }

    /// Carry the agents' trust entries for the paths `moving` took to the
    /// paths they have now; repeating it changes nothing.
    async fn move_agent_trust(&self, daemon: &dyn Daemon, moving: &Move) {
        let records = async {
            let repo = self.repository(&moving.repository).await?;
            let workspaces = self.repository_workspaces(&repo.id).await?;
            anyhow::Ok((repo, workspaces))
        };
        match records.await {
            Ok((repo, workspaces)) => {
                let moves = moved_paths(&moving.record, &repo, &workspaces);
                daemon.agents().trust_moved(&repo, moves).await;
            }
            Err(error) => log!(
                "agent trust not moved to {}: {error:#}",
                moving.record.destination.display()
            ),
        }
    }

    /// Repair Git's links between the checkout and its present worktrees,
    /// including the seed's, then verify each workspace still owns its
    /// worktree before recording its admin directory.
    async fn reconnect_worktrees(&self, daemon: &dyn Daemon, id: &RepositoryId) -> Result<()> {
        let repo = self.repository(id).await?;
        let mut present = Vec::new();
        for workspace in self.repository_workspaces(id).await? {
            if off_runtime::exists(&workspace.path).await? {
                present.push(workspace);
            }
        }
        let mut paths: Vec<_> = present.iter().map(|w| w.path.clone()).collect();
        let seed = crate::seed::Layout::of(&repo).worktree();
        if off_runtime::exists(&seed).await? {
            paths.push(seed);
        }
        git::repair_worktrees(&repo.path, &paths).await?;
        for workspace in &present {
            daemon.worktrees().record_moved_worktree(workspace).await?;
        }
        Ok(())
    }
}

/// Records what `decision` changed of `moving`, the claim of this daemon
/// run carrying out the step it starts.
fn apply(
    tx: &Write<'_>,
    records: &dyn Records,
    moving: &Move,
    decision: &Decision,
    claim: ClaimId,
) -> Result<()> {
    match decision.change {
        Some(Change::PointAtDestination) => point_at_destination(tx, records, moving)?,
        Some(Change::RestoreStates) => {
            for (workspace, state) in &moving.record.states {
                (records.spaces()).restore_workspace_state(tx, workspace, *state)?;
            }
        }
        None => {}
    }
    let id = moving.id;
    match decision.next {
        Next::Finish => {
            crate::records::stand(tx, &moving.repository, RepositoryState::Registered)?;
            RepositoryOperations::finish(tx, id);
            return Ok(());
        }
        Next::Stay => {}
        Next::Move(to) => {
            let moved = MoveSteps::transition(tx, &id, &[moving.state], to)?;
            ensure!(
                moved == Transition::Moved,
                "repository move {id} changed while its decision was recorded"
            );
        }
    }
    RepositoryOperations::claim(tx, id, claim.into())
}

/// Point every record inside the moved directory at the destination.
fn point_at_destination(tx: &Write<'_>, records: &dyn Records, moving: &Move) -> Result<()> {
    let MoveRecord {
        source,
        destination,
        ..
    } = &moving.record;
    let repository = crate::records::one(&tx.state(), &moving.repository)?;
    crate::records::write(tx, &super::paths::moved(repository, source, destination))?;
    rebase_recorded_paths(tx, records, &moving.repository, source, destination)
}

/// Refuse `effect` of the move of `record`, which stands at `state`, unless
/// what its directories hold now still decides it: a directory that went
/// since the decision may have left the other one the only copy.
fn ensure_still_due(state: MoveState, record: &MoveRecord, effect: Effect) -> Result<()> {
    let decision = decide::decide(state, record, &Event::Found(found(record)?))?;
    ensure!(
        decision.effect == Some(effect),
        "the directories of the move to {} changed; run shoal repo move again",
        record.destination.display()
    );
    Ok(())
}

/// What the directories of the move of `record` hold now.
fn found(record: &MoveRecord) -> Result<Found> {
    Ok(Found {
        source: is_directory(&record.source, &record.source_id)?,
        renamed: is_directory(&record.destination, &record.source_id)?,
        reserved: is_directory(&record.destination, &record.destination_id)?,
    })
}

/// The paths of `repo` and its `workspaces` that the move of `record` took
/// from its source, each as it was there with the one it has now.
fn moved_paths(
    record: &MoveRecord,
    repo: &Repository,
    workspaces: &[Workspace],
) -> Vec<(PathBuf, PathBuf)> {
    let paths = [&repo.path, &repo.workspaces_dir]
        .into_iter()
        .chain(workspaces.iter().map(|workspace| &workspace.path));
    let mut moves = Vec::new();
    for path in paths {
        let Ok(inside) = path.strip_prefix(&record.destination) else {
            continue;
        };
        // Joining nothing would add a trailing separator.
        let from = match inside.as_os_str().is_empty() {
            true => record.source.clone(),
            false => record.source.join(inside),
        };
        let moved = (from, path.clone());
        if !moves.contains(&moved) {
            moves.push(moved);
        }
    }
    moves
}

fn utf8(path: &Path) -> Result<&str> {
    path.to_str().context("repository directory is not UTF-8")
}

/// Point what other subsystems record inside `source`, the directory of the
/// repository `id` that moved, at `destination`.
fn rebase_recorded_paths(
    tx: &Write<'_>,
    records: &dyn Records,
    id: &RepositoryId,
    source: &Path,
    destination: &Path,
) -> Result<()> {
    (records.spaces()).rebase_workspace_paths(tx, id, source, destination)?;
    (records.alerts()).rebase_attachments(tx, source, destination)?;
    (records.approvals()).rebase_proposal_files(tx, source, destination)
}

/// Refuse a repository whose records show it in use: a lease that handed its
/// checkout to a caller, a command or agent unless `running` lets the caller
/// stop it, a chat, a queued launch or a starting CI job, or a workspace in
/// another lifecycle operation. Returns each workspace's state.
fn movable_records(
    db: &Read<'_>,
    records: &dyn Records,
    id: &RepositoryId,
    running: Running,
) -> Result<BTreeMap<SpaceId, WorkspaceState>> {
    let activity = crate::uses::activity(db, records, id)?;
    ensure!(
        !activity.checkout_leased,
        "the repository checkout is leased as a resource; release it first"
    );
    ensure!(
        running == Running::StoppedFirst || !crate::contents::repository_has_executions(db, id)?,
        "a command or agent is running in a workspace of the repository; stop it first"
    );
    ensure!(
        !activity.chats,
        "a chat is running in the repository; wait for it to finish"
    );
    ensure!(
        !activity.launches,
        "agent launches are queued for the repository; wait for it to finish"
    );
    for (workspace, state) in &activity.workspace_states {
        ensure!(
            matches!(state, WorkspaceState::Ready | WorkspaceState::Failed),
            "a workspace of the repository is {state}; wait for it to finish"
        );
        ensure!(
            !records.spaces().changing_branch(db.state(), workspace),
            "a workspace of the repository has an unfinished branch change; run its shoal branch command again to finish it"
        );
    }
    Ok(activity.workspace_states)
}

/// Whether `path` is still the real directory recorded as `identity`.
fn is_directory(path: &Path, identity: &str) -> Result<bool> {
    Ok(is_real_directory(path)? && has_directory_identity(path, identity)?)
}

/// Delete `path` when it is the directory recorded as `identity`, leaving a
/// replacement alone.
fn remove_recorded(path: &Path, identity: &str) -> Result<()> {
    if is_directory(path, identity)? {
        fs::remove_dir_all(path).with_context(|| format!("remove {}", path.display()))?;
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests;
