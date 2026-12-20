//! A new workspace's preparation that waits before it creates the worktree:
//! for the blockers of the launch waiting to open the workspace, and for
//! disk space while protection holds back new starts. See
//! `docs/design/spaces.md`.
pub mod inputs;
pub(crate) mod records;

use crate::Spaces;
use crate::daemon::{Daemon, Records};
use records::{StoredPreparation, StoredWait};
use shoal_store::Write;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use anyhow::{Context as _, Result, bail};
use shoal_ids::{firing_ids::FiringId, space_ids::SpaceId};
use shoal_protocol::hub::routing::VouchedSpace;
use shoal_protocol::space_names::SpaceSelector;

use shoal_store::State;
use shoal_store::watches::Changes;

use crate::{
    model::{PreparationWait, Workspace},
    protocol::operations::{Failure, OperationSpec, Preparation},
    {blockers::Readiness, log, scope::Caller},
};

/// `for_agent` when a launch's agent waits to open the workspace.
pub(super) struct PreparationStart {
    pub steps: Preparation,
    pub env: Option<BTreeMap<String, String>>,
    pub for_agent: bool,
}

enum Gate {
    Open,
    Closed(PreparationWait),
}

struct Waiting {
    workspace: SpaceId,
    for_agent: bool,
    waits: PreparationWait,
}

/// Also holds the caller in whose scope it runs.
struct Claimed {
    steps: Preparation,
    env: Option<BTreeMap<String, String>>,
    caller: Caller,
}

impl Spaces {
    /// Records it waiting, and returns whether it does.
    pub(super) async fn hold_preparation(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        start: &PreparationStart,
        caller: &Caller,
    ) -> Result<bool> {
        match self
            .preparation_gate(daemon, &workspace.id, start.for_agent)
            .await?
        {
            Gate::Open => Ok(false),
            Gate::Closed(waits) => {
                (self.record_waiting_preparation(&workspace.id, start, caller, &waits)).await?;
                Ok(true)
            }
        }
    }

    /// Start the waiting preparations `changes` names, every one on a
    /// rebuild, that what they wait for allows, and record what each other
    /// one waits for now. None starts while an exit holds back new work.
    pub async fn start_waiting_preparations(
        &self,
        daemon: &Arc<dyn Daemon>,
        changes: &Changes,
    ) -> Result<()> {
        if self.gates.exiting().is_some() {
            return Ok(());
        }
        let state = self.store.state();
        for waiting in waiting_preparations(&state, inputs::changed_workspaces(changes)) {
            let workspace = waiting.workspace.clone();
            if let Err(error) = self.advance_waiting(daemon, waiting).await {
                log!("the waiting preparation of {workspace} did not advance: {error:#}");
            }
        }
        Ok(())
    }

    /// The workspace whose waiting preparation starts the agent of the
    /// launch from `firing`.
    pub fn firing_preparation(&self, firing: &FiringId) -> Option<SpaceId> {
        records::of_firing(&self.store.state(), firing)
    }

    /// Refuses an explicit preparation, as `shoal setup` starts one, while
    /// the workspace's own preparation waits for work or disk space, which
    /// starts it once that clears. One that waits for its stopped agent
    /// waits no longer, once its base space has a branch. A worktree the
    /// space writes without working there has no such wait.
    pub async fn admit_explicit_preparation(&self, spec: &OperationSpec) -> Result<()> {
        let OperationSpec::Prepare {
            workspace,
            worktree,
            ..
        } = spec
        else {
            return Ok(());
        };
        let workspace = self.workspace_at(workspace, worktree.as_ref()).await?;
        self.ensure_held(&workspace, worktree.as_ref())?;
        if worktree.is_some() {
            return Ok(());
        }
        shoal_protocol::target_checks::setup_wait(
            &workspace,
            workspace.preparation_waits.as_ref(),
        )?;
        if workspace.preparation_waits.is_some() {
            self.end_stopped_wait(&workspace).await?;
        }
        Ok(())
    }

    /// Refuses while its base space has no branch, or the workspace it
    /// copies is still preparing, which its worktree needs: the wait stays
    /// for a `shoal setup` once that ends.
    async fn end_stopped_wait(&self, workspace: &Workspace) -> Result<()> {
        if let Some(space) = self.unready_base_space(&workspace.id).await? {
            bail!(
                "the preparation of {} needs the branch of its base space {space}; run `shoal setup` again once {space} has one",
                workspace.name
            );
        }
        if let Some(space) = self.unprepared_copy_source(&workspace.id).await? {
            bail!(
                "the preparation of {} copies {space}, which is still preparing; run `shoal setup` again once {space} is ready",
                workspace.name
            );
        }
        let id = workspace.id.clone();
        (self.store).write(move |db| end_wait(db, &id)).await
    }

    /// Once the waiting launch's blockers are done, the base space it names
    /// has a branch, the workspace it copies is prepared, and disk space
    /// allows.
    /// One whose launch was cancelled waits for an explicit preparation.
    async fn preparation_gate(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        for_agent: bool,
    ) -> Result<Gate> {
        let readiness = daemon.queue().opening_readiness(id).await?;
        if let Some(wait) = progress_wait(&self.store.state(), id) {
            return Ok(Gate::Closed(wait));
        }
        match readiness {
            Some(Readiness::Waiting(blocked_by)) => {
                return Ok(Gate::Closed(PreparationWait::Blockers { blocked_by }));
            }
            Some(Readiness::Ready) => {}
            None if for_agent => return Ok(Gate::Closed(PreparationWait::Stopped)),
            None => {}
        }
        if let Some(space) = self.unready_base_space(id).await? {
            let space = space.to_string();
            return Ok(Gate::Closed(PreparationWait::Base { space }));
        }
        if let Some(space) = self.unprepared_copy_source(id).await? {
            let space = space.to_string();
            return Ok(Gate::Closed(PreparationWait::Copy { space }));
        }
        if daemon.queue().disk_holds_back_starts().await? {
            return Ok(Gate::Closed(PreparationWait::Disk));
        }
        Ok(progress_wait(&self.store.state(), id).map_or(Gate::Open, Gate::Closed))
    }

    /// Otherwise records what it waits for now, when that changed.
    async fn advance_waiting(&self, daemon: &Arc<dyn Daemon>, waiting: Waiting) -> Result<()> {
        let Waiting {
            workspace,
            for_agent,
            waits,
        } = waiting;
        // A stopped one waits for an explicit preparation alone.
        if waits == PreparationWait::Stopped {
            return Ok(());
        }
        match self
            .preparation_gate(&**daemon, &workspace, for_agent)
            .await?
        {
            Gate::Closed(now) if now == waits => Ok(()),
            Gate::Closed(now) => (self.note_preparation_wait(&workspace, (&waits, &now))).await,
            Gate::Open => {
                self.release_preparation(daemon, &workspace).await;
                Ok(())
            }
        }
    }

    /// A preparation that cannot start fails as one that ran would, which
    /// its start's coordinator or the user hears of.
    pub async fn release_preparation(&self, daemon: &Arc<dyn Daemon>, id: &SpaceId) {
        let released = async {
            let Some(Claimed { steps, env, caller }) = self.claim_release(id).await? else {
                return Ok(None);
            };
            let workspace = SpaceSelector::id(id);
            let spec = OperationSpec::Prepare {
                workspace,
                worktree: None,
                steps,
            };
            (self.start_operation(daemon, spec, env, &caller).await).map(Some)
        };
        match released.await {
            Ok(Some(operation)) => self.report_preparation_failure(daemon, (id, None), &operation),
            Ok(None) => {}
            Err(error) => {
                let message = format!("{error:#}");
                let failure = Failure::Failed { message };
                (self.tell_preparation_failure(&**daemon, (id, None), &failure)).await;
            }
        }
    }

    async fn claim_release(&self, id: &SpaceId) -> Result<Option<Claimed>> {
        let (claiming, records) = (id.clone(), self.records.clone());
        (self.store)
            .write(move |tx| claim_waiting(tx, &*records, &claiming))
            .await
    }

    /// Runs in the scope of `caller`, whose space another machine may run.
    async fn record_waiting_preparation(
        &self,
        id: &SpaceId,
        start: &PreparationStart,
        caller: &Caller,
        waits: &PreparationWait,
    ) -> Result<()> {
        let id = id.clone();
        let steps = start.steps.clone().into();
        let (env, for_agent) = (start.env.clone(), start.for_agent);
        let scope_space_id = caller.space_id.clone().unless_root();
        let vouched = caller.vouched.as_deref().cloned();
        let waits = waits.clone().into();
        self.store
            .write(move |db| {
                let worktree_id = shoal_store::spaces::worktree_of(&db.state(), &id)
                    .context("the workspace has no worktree")?;
                let waiting = StoredPreparation {
                    workspace_id: id,
                    worktree_id,
                    steps,
                    env,
                    scope_space_id,
                    vouched,
                    for_agent,
                    waits,
                };
                records::record(db, waiting);
                Ok(())
            })
            .await
    }

    /// Does nothing when what it waits for changed since, as a stop that
    /// cancelled its agent changes it.
    pub async fn note_preparation_wait(
        &self,
        id: &SpaceId,
        (was, now): (&PreparationWait, &PreparationWait),
    ) -> Result<()> {
        let (id, was, now) = (id.clone(), StoredWait::from(was.clone()), now.clone());
        self.store
            .write(move |db| {
                let waiting = records::of(&db.state(), &id).filter(|waiting| waiting.waits == was);
                if let Some(waiting) = waiting {
                    records::wait_for(db, waiting, &now);
                }
                Ok(())
            })
            .await
    }
}

/// As a stop or cancelling its agent's launch leaves it, until an explicit
/// preparation runs it.
pub fn note_stopped(db: &Write<'_>, id: &SpaceId) -> Result<()> {
    if let Some(waiting) = records::of(&db.state(), id) {
        records::wait_for(db, waiting, &PreparationWait::Stopped);
    }
    Ok(())
}

pub(crate) fn update_blockers(
    tx: &Write<'_>,
    id: &SpaceId,
    blockers: &[shoal_protocol::progress::RecordedBlocker],
) {
    if let Some(waiting) = records::of(&tx.state(), id)
        && matches!(waiting.waits, StoredWait::Blockers { .. })
    {
        let blocked_by = blockers
            .iter()
            .map(|blocker| blocker.target.clone())
            .collect();
        records::wait_for(tx, waiting, &PreparationWait::Blockers { blocked_by });
    }
}

fn progress_wait(state: &State, id: &SpaceId) -> Option<PreparationWait> {
    let progress = crate::progress::current(state, id)?;
    let blocked_by = progress
        .blockers
        .into_iter()
        .map(|blocker| blocker.target)
        .collect::<Vec<_>>();
    (!blocked_by.is_empty()).then_some(PreparationWait::Blockers { blocked_by })
}

/// The waiting preparations of `workspaces`, or every one.
fn waiting_preparations(state: &State, workspaces: Option<BTreeSet<SpaceId>>) -> Vec<Waiting> {
    let waiting = match workspaces {
        Some(workspaces) => (workspaces.iter())
            .filter_map(|id| records::of(state, id))
            .collect(),
        None => records::all(state),
    };
    (waiting.into_iter())
        .map(|waiting| Waiting {
            workspace: waiting.workspace_id,
            for_agent: waiting.for_agent,
            waits: waiting.waits.into(),
        })
        .collect()
}

/// For one that starts another way.
fn end_wait(db: &Write<'_>, id: &SpaceId) -> Result<()> {
    records::forget(db, id);
    Ok(())
}

/// Only while it still waits, unstopped, and, where it waits for an agent,
/// that agent's launch still waits to open the workspace: a stop since its
/// gate was read keeps it waiting.
fn claim_waiting(db: &Write<'_>, records: &dyn Records, id: &SpaceId) -> Result<Option<Claimed>> {
    let launch_waits = records.queue().launch_waits_to_open(&db.state(), id);
    let Some(waiting) = records::of(&db.state(), id) else {
        return Ok(None);
    };
    if waiting.waits == StoredWait::Stopped || (waiting.for_agent && !launch_waits) {
        return Ok(None);
    }
    if let Some(wait) = progress_wait(&db.state(), id) {
        records::wait_for(db, waiting, &wait);
        return Ok(None);
    }
    records::forget(db, id);
    let caller = scope_caller(waiting.scope_space_id, waiting.vouched);
    Ok(Some(Claimed {
        steps: waiting.steps.into(),
        env: waiting.env,
        caller,
    }))
}

/// The caller a preparation runs as once it stops waiting: as another
/// machine vouched for its scope's space at the start, where that machine
/// runs the space, else as that space here.
pub(crate) fn scope_caller(scope: Option<SpaceId>, vouched: Option<VouchedSpace>) -> Caller {
    match vouched {
        Some(vouched) => Caller::vouched_for(vouched),
        None => Caller::of_space(SpaceId::or_root(scope.as_ref())),
    }
}
