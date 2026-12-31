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
use shoal_store::{self as store, State, Write};

use super::Running;
use super::decide::{self, Change, Decision, Effect, Event, Found, Next};
use super::steps::{MoveState, MoveSteps};
use crate::operations::{RepositoryOperation, RepositoryOperationRecord, RepositoryOperations};
use crate::{Repositories, daemon::Daemon, daemon::Records};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MoveRecord {
    pub source: PathBuf,
    pub destination: PathBuf,
    /// The source directory's identity, which a rename carries to the
    /// destination.
    pub source_id: String,
    pub destination_id: String,
    pub states: BTreeMap<SpaceId, WorkspaceState>,
}

struct Move {
    id: OperationId,
    repository: RepositoryId,
    state: MoveState,
    record: MoveRecord,
}

impl Move {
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

fn recorded(state: &State, id: &RepositoryId) -> Result<Option<Move>> {
    let operations = operation_kinds::of_subject::<RepositoryOperations>(state, id);
    (operations.into_iter())
        .find(|operation| operation.kind == RepositoryOperationKind::Move)
        .map(Move::read)
        .transpose()
}

pub fn destinations(state: &State) -> Result<Vec<PathBuf>> {
    let kind = RepositoryOperationKind::Move;
    let moves = operation_kinds::of_kind::<RepositoryOperations>(state, kind);
    (moves.into_iter())
        .map(|operation| Ok(Move::read(operation)?.record.destination))
        .collect()
}

impl Repositories {
    pub(super) fn pending_moves(&self) -> Vec<RepositoryId> {
        let state = self.store.state();
        let kind = RepositoryOperationKind::Move;
        let moves = operation_kinds::of_kind::<RepositoryOperations>(&state, kind);
        (moves.into_iter())
            .map(|operation| operation.subject.clone())
            .collect()
    }

    pub(super) fn movable_states(&self, id: &RepositoryId, running: Running) -> Result<()> {
        movable_records(&self.store.state(), &*self.records, id, running).map(drop)
    }

    /// Refused when something started using the repository since it was checked.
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
                let states = movable_records(&tx.state(), &*records, &id, Running::Refused)?;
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

    pub(crate) async fn switch_move(&self, id: &RepositoryId, registry: &Claim) -> Result<()> {
        self.advance(id, Event::Moved, registry).await.map(drop)
    }

    /// Only directories with their recorded identity are deleted. Callers hold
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

    async fn carry_out(&self, daemon: &dyn Daemon, effect: Effect, moving: &Move) -> Result<()> {
        // Read back in an earlier state, a move whose source is half deleted
        // would delete the copy.
        self.store.sync().await?;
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

    /// Repeating it changes nothing.
    async fn move_agent_trust(&self, daemon: &dyn Daemon, moving: &Move) {
        let records = async {
            let repo = self.repository(&moving.repository).await?;
            let worktrees = self.repository_worktrees(&repo.id).await?;
            anyhow::Ok((repo, worktrees))
        };
        match records.await {
            Ok((repo, worktrees)) => {
                let moves = moved_paths(&moving.record, &repo, &worktrees);
                daemon.agents().trust_moved(&repo, moves).await;
            }
            Err(error) => log!(
                "agent trust not moved to {}: {error:#}",
                moving.record.destination.display()
            ),
        }
    }

    /// Verifies each worktree is still its record's before recording its
    /// admin directory.
    async fn reconnect_worktrees(&self, daemon: &dyn Daemon, id: &RepositoryId) -> Result<()> {
        let repo = self.repository(id).await?;
        let mut present = Vec::new();
        for worktree in self.repository_worktrees(id).await? {
            if off_runtime::exists(&worktree.path).await? {
                present.push(worktree);
            }
        }
        let mut paths: Vec<_> = present.iter().map(|w| w.path.clone()).collect();
        let seeds = crate::seed::SeedDir::of(&repo);
        paths.extend(off_runtime::run(move || Ok(seeds.worktrees())).await?);
        git::repair_worktrees(&repo.path, &paths).await?;
        for worktree in &present {
            daemon.worktrees().record_moved_worktree(worktree).await?;
        }
        Ok(())
    }
}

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

/// A directory that went since the decision may have left the other one the
/// only copy.
fn ensure_still_due(state: MoveState, record: &MoveRecord, effect: Effect) -> Result<()> {
    let decision = decide::decide(state, record, &Event::Found(found(record)?))?;
    ensure!(
        decision.effect == Some(effect),
        "the directories of the move to {} changed; run shoal repo move again",
        record.destination.display()
    );
    Ok(())
}

fn found(record: &MoveRecord) -> Result<Found> {
    Ok(Found {
        source: is_directory(&record.source, &record.source_id)?,
        renamed: is_directory(&record.destination, &record.source_id)?,
        reserved: is_directory(&record.destination, &record.destination_id)?,
    })
}

fn moved_paths(
    record: &MoveRecord,
    repo: &Repository,
    worktrees: &[Workspace],
) -> Vec<(PathBuf, PathBuf)> {
    let paths = [&repo.path, &repo.workspaces_dir]
        .into_iter()
        .chain(worktrees.iter().map(|worktree| &worktree.path));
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

fn movable_records(
    state: &State,
    records: &dyn Records,
    id: &RepositoryId,
    running: Running,
) -> Result<BTreeMap<SpaceId, WorkspaceState>> {
    let activity = crate::uses::activity(state, records, id);
    ensure!(
        !activity.checkout_leased,
        "the repository checkout is leased as a resource; release it first"
    );
    ensure!(
        running == Running::StoppedFirst || !crate::contents::repository_has_executions(state, id),
        "a command or agent is running in a workspace of the repository; stop it first"
    );
    ensure!(
        !activity.chats,
        "a space without a worktree is running in the repository; wait for it to finish"
    );
    ensure!(
        !activity.launches,
        "agent launches are queued for the repository; wait for it to finish"
    );
    for (workspace, workspace_state) in &activity.workspace_states {
        ensure!(
            matches!(
                workspace_state,
                WorkspaceState::Ready | WorkspaceState::Failed
            ),
            "a workspace of the repository is {workspace_state}; wait for it to finish"
        );
        ensure!(
            !records.spaces().changing_branch(state, workspace),
            "a workspace of the repository has an unfinished branch change; run its shoal branch command again to finish it"
        );
    }
    Ok(activity.workspace_states)
}

fn is_directory(path: &Path, identity: &str) -> Result<bool> {
    Ok(is_real_directory(path)? && has_directory_identity(path, identity)?)
}

fn remove_recorded(path: &Path, identity: &str) -> Result<()> {
    if is_directory(path, identity)? {
        fs::remove_dir_all(path).with_context(|| format!("remove {}", path.display()))?;
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests;
