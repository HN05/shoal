//! The launches waiting for the setup of a workspace.
use shoal_daemon_base::callers::Caller;
use shoal_ids::{queue_entry_ids::QueueEntryId, space_ids::SpaceId};
use shoal_protocol::space_names::SpaceSelector;
use shoal_store::{State, Write};
use std::collections::HashSet;

use anyhow::{Result, bail, ensure};
use shoal_store::agent_queue::EntryState;

use super::blockers;
use super::pooled::PoolClaim;
use super::store::record::{self, Entry, StoredQueued};
use super::store::{copy_launch_waiting, entry};
use crate::Agents;
use crate::config::permissions::PermissionsConfig;
use crate::daemon::{Daemon, Records};
use crate::follow_ups::FollowUps;
use crate::log;
use crate::model::{PreparationHold, PreparationWait, QueueEntry};
use crate::state::QueueKind;
use crate::state::QueueState;
use crate::state::WorkspaceState;
use shoal_store;

/// The waiting launches in `workspace`, which wait for its failed setup,
/// as `shoal resume` finds them among the queue's entries.
fn awaiting_setup<'s>(state: &'s State, workspace: &SpaceId) -> Vec<Entry<'s>> {
    (record::of_space(state, workspace).into_iter())
        .filter(|entry| entry.kind() == QueueKind::Launch && entry.state() == QueueState::Queued)
        .collect()
}

/// A starting launch in a workspace whose setup failed.
struct FailedStart {
    id: QueueEntryId,
    workspace: SpaceId,
}

impl Agents {
    /// Start at once each launch waiting to open `workspace` that its start
    /// asked to, now that nothing blocks it, unless its caller holds it;
    /// one that cannot start stays for the queue to admit. While the queue
    /// holds admission, as on a paused machine, all stay, and their at-once
    /// admission lapses: the slot each held goes, and the queue admits them
    /// as any other once it admits again.
    pub async fn start_released_at_once(
        &self,
        daemon: &dyn Daemon,
        workspace: &SpaceId,
    ) -> Result<()> {
        let _gate = self.claim_admission().await?;
        if self.agent_queue.holds_admission() || self.launch_blocked(&self.store.state(), workspace)
        {
            let workspace = workspace.to_owned();
            return (self.store)
                .write(move |db| lapse_at_once(db, &workspace))
                .await;
        }
        let won = won_start(&self.store.state(), &*self.records, workspace).is_some();
        if won && !self.asked_at_once(workspace) {
            if let Err(error) = self.admit_waiting(daemon, None).await {
                log!("admission after setup in {workspace} failed: {error:#}");
            }
            return Ok(());
        }
        let workspace = workspace.to_owned();
        let released = released_at_once(&self.store.state(), &workspace);
        // A restore that runs the agent itself holds its entry meanwhile.
        let held = self.agent_queue.held();
        for id in released.into_iter().filter(|id| !held.contains(id)) {
            if let Err(error) = self.start_waiting_now(daemon, &id).await {
                log!("{id} did not start at once after its setup: {error:#}");
            }
        }
        Ok(())
    }

    /// Start the waiting entry `id` now, regardless of the limits. Requires
    /// the queue gate.
    async fn start_waiting_now(&self, daemon: &dyn Daemon, id: &QueueEntryId) -> Result<()> {
        let entry = self
            .waiting_entry(daemon, id.as_str(), Caller::root(), "")
            .await?;
        self.start_waiting(daemon, entry, false).await.map(drop)
    }

    /// Return to the queue each starting launch of a workspace whose setup
    /// failed once no operation works there, so no preparation leaves its
    /// agent waiting in its place, such as when the preparation's worker
    /// ended without doing so. Requires the queue gate.
    pub async fn return_failed_starts(&self) -> Result<()> {
        let preparing = self.operations.working_in();
        let returned = self
            .store
            .write(move |tx| return_failed_starts(tx, &preparing))
            .await?;
        for (entry, workspace) in returned {
            log!("returned {entry} to the agent queue to wait for the setup of {workspace}");
        }
        Ok(())
    }

    /// Release each launch that waits for a setup its workspace skips once no
    /// preparation there is left to release it. Shoal 0.28.13 prepared
    /// reviewers so that nothing did.
    pub async fn release_skipped_setup_waits(&self, daemon: &dyn Daemon) {
        let records = self.records.clone();
        let release = (self.store).write(move |tx| release_stranded(tx, &*records));
        let released = match release.await {
            Ok(released) => released,
            Err(error) => {
                return log!("launches waiting for skipped setups not released: {error:#}");
            }
        };
        for (workspace, follow_ups) in released {
            if let Err(error) = self.start_released_at_once(daemon, &workspace).await {
                log!("the launch in {workspace} did not start at once: {error:#}");
            }
            self.follow_up(daemon, follow_ups).await;
        }
    }

    /// The setup of `workspace` as a launch waiting for it names it, with what
    /// that setup itself waits for.
    pub(super) async fn setup_label(
        &self,
        daemon: &dyn Daemon,
        workspace: SpaceId,
    ) -> Result<String> {
        if daemon.repositories().waits_for_seed_build(&workspace) {
            return Ok("its setup, which waits for a seed build".to_owned());
        }
        let records = self.records.clone();
        let waits = (self.store)
            .read(move |db| records.setups().preparation_waits(db, &workspace))
            .await?;
        Ok(match waits {
            // The launch lists its own blockers beside its setup.
            None | Some(PreparationWait::Blockers { .. }) => "its setup".to_owned(),
            Some(waits) => format!("its setup, which waits for {waits}"),
        })
    }

    /// The workspace whose setup is all that the waiting launch `entry`
    /// waits for.
    pub(super) fn awaited_setup(&self, entry: &QueueEntry) -> Option<SpaceId> {
        let state = self.store.state();
        let workspace = entry.space()?;
        let only_setup = blockers::records::blocked(&state, &entry.id)
            && !blockers::records::held(&state, &entry.id)
            && !self.launch_blocked(&state, workspace);
        only_setup.then(|| workspace.clone())
    }

    /// Why the setup that a launch in `workspace` waits for does not run, with
    /// what starts it; none while one runs, or once it let its launches go.
    pub(super) async fn setup_hold(
        &self,
        daemon: &dyn Daemon,
        workspace: &SpaceId,
    ) -> Result<Option<String>> {
        let selector = SpaceSelector::id(workspace);
        let workspace = daemon.spaces().workspace(&selector).await?;
        // Read at once: a preparation lets the launches go before it ends.
        let state = self.store.state();
        if !blockers::records::setup_awaited(&state, &workspace.id) {
            return Ok(None);
        }
        let runs = (self.records.setups()).preparation_runs(&state, &workspace.id)?;
        // A failed post-setup hook leaves its workspace ready.
        let hold = (workspace.preparation_hold(runs))
            .or_else(|| (!runs).then_some(PreparationHold::Failed));
        Ok(hold.map(|hold| hold.refusal(&workspace.name, workspace.number)))
    }

    /// [`Self::setup_hold`] of the setup the waiting `entry` waits for, as far
    /// as its workspace, which a removal may take meanwhile, still tells.
    pub(super) async fn listed_setup_hold(
        &self,
        daemon: &dyn Daemon,
        entry: &QueueEntry,
    ) -> Option<String> {
        let workspace = entry.space().filter(|workspace| {
            entry.kind == QueueKind::Launch
                && blockers::records::setup_awaited(&self.store.state(), workspace)
        })?;
        match self.setup_hold(daemon, workspace).await {
            Ok(hold) => hold,
            Err(error) => {
                log!("the setup {} waits for was not read: {error:#}", entry.id);
                None
            }
        }
    }

    /// Have the waiting launch `entry` start once the setup of `workspace`
    /// ends, regardless of the limits, and that setup wait for no seed build.
    /// Refuses one whose setup needs the user first. Requires the queue gate.
    pub(super) async fn start_after_setup(
        &self,
        daemon: &dyn Daemon,
        entry: QueueEntry,
        workspace: &SpaceId,
    ) -> Result<QueueEntry> {
        if let Some(hold) = self.setup_hold(daemon, workspace).await? {
            bail!(hold);
        }
        let id = entry.id.clone();
        let marked = (self.store)
            .write(move |tx| {
                record::update(tx, &id, |entry| {
                    entry.starts_at_once = true;
                    entry.asked_at_once = true;
                })
            })
            .await?;
        ensure!(marked, "{} is no longer waiting", entry.name);
        daemon.repositories().recheck_seed_waits();
        Ok(entry)
    }

    /// Whether a caller asked for a launch waiting for the setup of
    /// `workspace` to start once that lets it, whatever the queue holds.
    pub fn asked_at_once(&self, workspace: &SpaceId) -> bool {
        (awaiting_setup(&self.store.state(), workspace).iter())
            .any(|entry| asked_at_once(entry.queued.entry()))
    }

    /// The launch waiting for the setup of `workspace`, if one does.
    pub async fn launch_awaiting_setup(&self, workspace: &SpaceId) -> Result<Option<QueueEntry>> {
        let state = self.store.state();
        let waiting = awaiting_setup(&state, workspace).into_iter().next();
        waiting.map(entry).transpose()
    }

    /// Give the permissions beside it to each launch `waiting` names and each
    /// failed launch `failed` names, in one transaction. Refuses them all when one no longer waits to
    /// open its workspace or to be restored.
    pub async fn give_launches(
        &self,
        waiting: Vec<(QueueEntryId, PermissionsConfig)>,
        failed: Vec<(QueueEntryId, PermissionsConfig)>,
    ) -> Result<()> {
        (self.store)
            .write(move |tx| give_launches(tx, waiting, failed))
            .await
    }
}

/// A failed post-setup hook can leave a workspace ready too. Only a
/// workspace that skipped setup is known to have no hook left to retry.
fn release_stranded(tx: &Write<'_>, records: &dyn Records) -> Result<Vec<(SpaceId, FollowUps)>> {
    let state = tx.state();
    let mut released = Vec::new();
    for workspace in blockers::records::awaited_setups(&state) {
        let skipped = shoal_store::spaces::workspace_row(&state, &workspace)
            .is_some_and(|row| row.setup_skipped && row.state == WorkspaceState::Ready);
        if skipped && !records.setups().preparation_runs(&state, &workspace)? {
            let follow_ups = blockers::release_setup_blockers(tx, &workspace);
            released.push((workspace, follow_ups));
        }
    }
    Ok(released)
}

/// Give the permissions beside it to each launch `waiting` names and each
/// failed launch `failed` names, refusing them all when one no longer waits
/// to open its workspace or to be restored.
pub(crate) fn give_launches(
    tx: &Write<'_>,
    waiting: Vec<(QueueEntryId, PermissionsConfig)>,
    failed: Vec<(QueueEntryId, PermissionsConfig)>,
) -> Result<()> {
    for (id, given) in given_keys(waiting) {
        let waits_in: Option<SpaceId> = shoal_store::agent_queue::get(&tx.state(), &id)
            .filter(|entry| entry.state == EntryState::Queued)
            .and_then(|entry| entry.space_id.clone());
        let opens = match waits_in {
            Some(space) => shoal_store::spaces::is_workspace(&tx.state(), &space),
            None => false,
        };
        let mut given = Some(given);
        let updated = opens
            && super::store::record::update_queued(tx, &id, |queued| {
                if let StoredQueued::Launch(launch) = queued {
                    launch.narrowing = given.take().unwrap_or_default();
                }
            })?;
        ensure!(
            updated && given.is_none(),
            "{id} no longer waits to open its workspace"
        );
    }
    for (id, given) in given_keys(failed) {
        super::failures::give(tx, &id, given)?;
    }
    Ok(())
}

/// The keys and values of the permissions `given` each launch.
fn given_keys(
    given: Vec<(QueueEntryId, PermissionsConfig)>,
) -> Vec<(QueueEntryId, std::collections::BTreeMap<String, String>)> {
    (given.into_iter())
        .map(|(id, given)| (id, shoal_store::narrowings::narrowing_keys(&given)))
        .collect()
}

/// The launches waiting to open `workspace` that their start asked to
/// start at once and that nothing blocks any longer.
fn released_at_once(state: &State, workspace: &SpaceId) -> Vec<QueueEntryId> {
    let released = (awaiting_setup(state, workspace).into_iter()).filter(|entry| {
        entry.queued.entry().starts_at_once && !super::blockers::records::blocked(state, entry.id())
    });
    super::store::ids(released)
}

/// Whether a caller asked for the launch `entry` to start at once, and that
/// has not lapsed.
fn asked_at_once(entry: &record::StoredEntry) -> bool {
    entry.starts_at_once && entry.asked_at_once
}

/// The claim of the pooled start of `workspace` that the hub granted this
/// machine.
pub(super) fn won_start(
    state: &State,
    records: &dyn Records,
    workspace: &SpaceId,
) -> Option<PoolClaim> {
    let claims = records.pool().pool_claims(state);
    (claims.into_iter()).find(|claim| claim.space == *workspace && claim.won())
}

/// Let the at-once admission of each launch waiting to open `workspace`
/// lapse.
fn lapse_at_once(db: &Write<'_>, workspace: &SpaceId) -> Result<()> {
    for id in released_at_once(&db.state(), workspace) {
        super::store::record::update(db, &id, |record| record.starts_at_once = false)?;
    }
    Ok(())
}

/// Return each starting launch of a workspace outside `preparing` whose
/// setup failed to the queue, returning each new entry with its workspace.
fn return_failed_starts(
    tx: &Write<'_>,
    preparing: &HashSet<SpaceId>,
) -> Result<Vec<(QueueEntryId, SpaceId)>> {
    let mut returned = Vec::new();
    for start in failed_starts(&tx.state())? {
        if !preparing.contains(&start.workspace) {
            returned.push(return_start(tx, start)?);
        }
    }
    Ok(returned)
}

/// The starting launches in workspaces whose setup failed.
fn failed_starts(state: &State) -> Result<Vec<FailedStart>> {
    let failed: HashSet<SpaceId> = (shoal_store::spaces::all_facts(state).into_iter())
        .filter(|space| space.state == Some(WorkspaceState::Failed) && !space.setup_finished)
        .map(|space| space.id)
        .collect();
    let starting = (shoal_store::agent_queue::all(state).into_iter())
        .filter(|entry| entry.kind() == QueueKind::Launch && entry.state == EntryState::Starting);
    Ok(starting
        .filter_map(|entry| {
            let workspace = (entry.space_id.clone()).filter(|space| failed.contains(space))?;
            Some(FailedStart {
                id: entry.id.clone(),
                workspace,
            })
        })
        .collect())
}

/// Replace `start` with a new entry, which no hold on the old one keeps
/// from admission, waiting for a retried setup to open its workspace,
/// returning the new entry with the workspace.
fn return_start(tx: &Write<'_>, start: FailedStart) -> Result<(QueueEntryId, SpaceId)> {
    let id = QueueEntryId::generate();
    copy_launch_waiting(tx, &start.id, &id, &start.workspace)?;
    blockers::wait_for_setup(tx, &id, &start.workspace);
    record::remove(tx, &start.id);
    Ok((id, start.workspace))
}
