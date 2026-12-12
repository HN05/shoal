//! The launches waiting for the setup of a workspace.
use shoal_daemon_base::callers::Caller;
use shoal_ids::{queue_entry_ids::QueueEntryId, space_ids::SpaceId};
use shoal_store::{Read, State, Write};
use std::collections::HashSet;

use anyhow::{Result, ensure};
use rusqlite::{OptionalExtension, params};

use super::blockers;
use super::store::record::StoredQueued;
use super::store::{ENTRY_COLUMNS, copy_launch_waiting, entry};
use crate::Agents;
use crate::config::permissions::PermissionsConfig;
use crate::daemon::{Daemon, Records};
use crate::log;
use crate::model::QueueEntry;
use crate::state::QueueKind;
use crate::state::QueueState;
use crate::state::WorkspaceState;
use shoal_store;

/// The waiting launches in the workspace `?1`, which wait for its failed
/// setup, as `shoal resume` finds them among the queue's entries.
const AWAITING_SETUP: &str = "FROM agent_queue WHERE kind=?2 AND state=?3 AND space_id=?1";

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
        if self.agent_queue.holds_admission() {
            let workspace = workspace.to_owned();
            return (self.store)
                .write(move |db| lapse_at_once(db, &workspace))
                .await;
        }
        // A won pooled start makes its room before it starts, whatever
        // passes ran while it prepared.
        if won_start(&self.store.state(), &*self.records, workspace)
            && let Err(error) = self.admit_waiting(daemon, None).await
        {
            log!("admission before the won start in {workspace} failed: {error:#}");
        }
        let workspace = workspace.to_owned();
        let released = (self.store)
            .read(move |db| released_at_once(db, &workspace))
            .await?;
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
    pub(super) async fn start_waiting_now(
        &self,
        daemon: &dyn Daemon,
        id: &QueueEntryId,
    ) -> Result<()> {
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

    /// The launch waiting for the setup of `workspace`, if one does.
    pub async fn launch_awaiting_setup(&self, workspace: &SpaceId) -> Result<Option<QueueEntry>> {
        let workspace = workspace.to_owned();
        self.store
            .read(move |db| {
                let query = format!("SELECT {ENTRY_COLUMNS} {AWAITING_SETUP}");
                let selection = params![workspace, QueueKind::Launch, QueueState::Queued];
                Ok(db.query_row(&query, selection, entry).optional()?)
            })
            .await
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

/// Give the permissions beside it to each launch `waiting` names and each
/// failed launch `failed` names, refusing them all when one no longer waits
/// to open its workspace or to be restored.
pub(crate) fn give_launches(
    tx: &Write<'_>,
    waiting: Vec<(QueueEntryId, PermissionsConfig)>,
    failed: Vec<(QueueEntryId, PermissionsConfig)>,
) -> Result<()> {
    for (id, given) in given_keys(waiting) {
        let waits_in: Option<SpaceId> = tx
            .query_row(
                "SELECT space_id FROM agent_queue WHERE id=?1 AND state=?2",
                params![id, QueueState::Queued],
                |row| row.get(0),
            )
            .optional()?
            .flatten();
        let opens = match waits_in {
            Some(space) => shoal_store::spaces::is_workspace(&tx.read(), &space)?,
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
fn released_at_once(db: &Read<'_>, workspace: &SpaceId) -> Result<Vec<QueueEntryId>> {
    let query = format!(
        "SELECT id,(SELECT record FROM queue_entries WHERE entry_id=agent_queue.id) AS record {AWAITING_SETUP}"
    );
    let selection = params![workspace, QueueKind::Launch, QueueState::Queued];
    let waiting = db
        .prepare(&query)?
        .query_map(selection, |row| {
            Ok((row.get(0)?, super::store::record::of(row)?.starts_at_once))
        })?
        .collect::<rusqlite::Result<Vec<(QueueEntryId, bool)>>>()?;
    Ok((waiting.into_iter())
        .filter(|(id, at_once)| *at_once && !super::blockers::records::blocked(db.state(), id))
        .map(|(id, _)| id)
        .collect())
}

/// Whether this machine won the pooled start of `workspace` from the hub.
pub(super) fn won_start(state: &State, records: &dyn Records, workspace: &SpaceId) -> bool {
    (records.pool().pool_claims(state).iter()).any(|claim| claim.space == *workspace && claim.won())
}

/// Let the at-once admission of each launch waiting to open `workspace`
/// lapse.
fn lapse_at_once(db: &Write<'_>, workspace: &SpaceId) -> Result<()> {
    for id in released_at_once(&db.read(), workspace)? {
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
    for start in failed_starts(&tx.read())? {
        if !preparing.contains(&start.workspace) {
            returned.push(return_start(tx, start)?);
        }
    }
    Ok(returned)
}

/// The starting launches in workspaces whose setup failed.
fn failed_starts(tx: &Read<'_>) -> Result<Vec<FailedStart>> {
    let failed: HashSet<SpaceId> = (shoal_store::spaces::all_facts(tx)?.into_iter())
        .filter(|space| space.state == Some(WorkspaceState::Failed) && !space.setup_finished)
        .map(|space| space.id)
        .collect();
    let starting = tx
        .prepare(
            "SELECT id,space_id FROM agent_queue
             WHERE kind=?1 AND state=?2",
        )?
        .query_map(params![QueueKind::Launch, QueueState::Starting], |row| {
            Ok((row.get(0)?, row.get::<_, Option<SpaceId>>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok((starting.into_iter())
        .filter_map(|(id, workspace)| {
            let workspace = workspace.filter(|workspace| failed.contains(workspace))?;
            Some(FailedStart { id, workspace })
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
    tx.execute("DELETE FROM agent_queue WHERE id=?1", [&start.id])?;
    Ok((id, start.workspace))
}
