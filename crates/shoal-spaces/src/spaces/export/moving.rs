//! Moves that end spaces here only once their destination has them. The
//! record lets a daemon restarted during a move finish it. See
//! `docs/design/moves.md`.
use crate::Spaces;
use crate::daemon::Daemon;
use std::{collections::HashSet, path::PathBuf, time::Duration};

use anyhow::{Context, Result};

use super::{Prepared, carried, records};
use crate::refusal::{Reason, Refusal};
use crate::{
    model::Space,
    removal::{InspectionPolicy, RemovalResult, UnsavedWork},
    stops::StopRequest,
    transfer::{
        Carrying, ExportedSpace, ManifestExt, MoveDestination, MovePhase, MoveRecord,
        StoppedExecutions,
    },
};
use shoal_ids::move_tickets::MoveTicket;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;

use crate::time::UnixTime;

/// How long a move holds its package for the joined machine that started
/// it, after packing and after each read, before Shoal finishes it as one
/// whose reader went. A copy's package waits as long for its reader.
pub const HELD_FOR_READER: Duration = Duration::from_secs(30 * 60);

/// `carrying` says which spaces below go with it, and `unsaved` is the work
/// the caller saw that its end may delete. `again` packs again under the
/// move's record, as only the move's finisher does. The move's later steps
/// name its `ticket`, so a step of a move that ended never acts on a later
/// one.
pub struct MovePacking {
    pub unsaved: UnsavedWork,
    pub destination: MoveDestination,
    pub carrying: Carrying,
    pub again: bool,
    pub ticket: MoveTicket,
}

impl Spaces {
    /// Records the move, then stops the agents of the space and the spaces
    /// that go with it, saving their sessions, and writes the package while
    /// they stay here: each workspace at a new checkpoint, which the record
    /// keeps for [`Self::end_moved_space`]. Another recorded move of the
    /// space refuses it before anything else can, so its caller never takes
    /// that move for its own.
    pub async fn export_moving_space(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        packing: MovePacking,
    ) -> Result<ExportedSpace> {
        let space = self.running_space(selector).await?;
        let resumed = self.resumed_move(&space, &packing).await?;
        let destination = &packing.destination;
        let file = self.move_package(&space.id, destination)?;
        shoal_daemon_base::writable::ensure_writable(crate::transfer::directory(&file)).await?;
        let mut record = match resumed {
            Some(record) => record,
            None => self.record_space_move(daemon, &space, &packing).await?,
        };
        let prepared = self
            .prepare_moving(daemon, space, &packing.carrying)
            .await?;
        let exported = self.write_prepared(daemon, prepared, file).await?;
        record.checkpoints = exported.manifest.checkpoints();
        record.phase = records::decide::packed(destination);
        self.record_packed(&record).await?;
        // What reads the package ends the space once it read it.
        if destination.read_by_its_starter() {
            self.hold_for_reader(&record.space).await?;
        }
        Ok(exported)
    }

    /// Takes only the work the move's caller saw, and only while each
    /// workspace still has what its checkpoint in the package keeps, checked
    /// before the removal and again once its removal hooks ran. The issues'
    /// forge assignees stay for the spaces there, and the spaces below that
    /// a selection does not carry stay here. The move ends either way, and
    /// the agent that asked for it after its turn hears when its space did
    /// not end here.
    pub async fn end_moved_space(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        ticket: &MoveTicket,
    ) -> Result<RemovalResult> {
        let space = self.space(selector).await?;
        let mut record = self.ticketed_move(&space.id, ticket).await?;
        self.record_delivered(&space.id, ticket).await?;
        record.phase = MovePhase::Delivered;
        let ended = self.end_delivered(daemon, &space, &record).await;
        let after_turn = self.forget_move(&record).await;
        if let Some(text) = unended_message(&ended, after_turn) {
            self.tell_mover(daemon, &record.space, text).await;
        }
        ended
    }

    /// Returns the executions whose stopped work its spaces saved once it
    /// stopped their agents, which the caller restores here when the
    /// destination has nothing of them, but for the spaces that retire now.
    /// Empty when nothing recorded the move `ticket`, which leaves a later
    /// move of the space as it is. The agent that asked for a move after its
    /// turn hears that its space stays here for `reason`, and the hub hears
    /// that the spaces stay.
    pub async fn abandon_move(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        reason: &str,
        ticket: &MoveTicket,
    ) -> Result<StoppedExecutions> {
        let id = self.moving_space_id(selector).await?;
        let record = self.move_record(&id).await?;
        let Some(record) = record.filter(|record| record.ticket == *ticket) else {
            return Ok(StoppedExecutions::new());
        };
        let mut stopped = self.stopped_since(daemon, &record).await;
        let retiring = self.retiring_after_moves.lock().unwrap().clone();
        stopped.retain(|space, _| !retiring.contains(space));
        if self.forget_move(&record).await {
            let text = format!("Your space did not move: {reason}");
            self.tell_mover(daemon, &record.space, text).await;
        }
        daemon.claims().move_kept().await;
        Ok(stopped)
    }

    /// Selects by ID once the space is gone.
    async fn moving_space_id(&self, selector: &SpaceSelector) -> Result<SpaceId> {
        match self.space(selector).await {
            Ok(space) => Ok(space.id),
            Err(error) => selector.given_id().cloned().ok_or(error),
        }
    }

    /// Only what they saved beyond what they saved before. A space that is
    /// gone saved none here.
    async fn stopped_since(&self, daemon: &dyn Daemon, record: &MoveRecord) -> StoppedExecutions {
        let mut stopped = StoppedExecutions::new();
        for (space, before) in &record.saved_before {
            let Ok(saved) = daemon
                .agents()
                .saved_executions(&SpaceSelector::id(space))
                .await
            else {
                continue;
            };
            let now = saved.into_iter();
            let since = now.filter(|id| !before.contains(id)).collect();
            stopped.insert(space.clone(), since);
        }
        stopped
    }

    pub async fn recorded_moves(&self) -> Result<Vec<MoveRecord>> {
        records::all(&self.store.state())
    }

    async fn record_packed(&self, record: &MoveRecord) -> Result<()> {
        let packed = record.clone();
        (self.store)
            .write(move |tx| records::packed(tx, &packed))
            .await
    }

    /// Refuses a later move of the space, which a step of an ended move
    /// never ends.
    async fn record_delivered(&self, space: &SpaceId, ticket: &MoveTicket) -> Result<()> {
        let (space, ticket) = (space.clone(), ticket.clone());
        (self.store)
            .write(move |tx| records::delivered(tx, &space, &ticket))
            .await
    }

    /// Nothing of the package of the move of `space` left this machine.
    pub async fn record_unread_move(&self, space: &SpaceId, ticket: &MoveTicket) -> Result<()> {
        let (space, ticket) = (space.clone(), ticket.clone());
        (self.store)
            .write(move |tx| records::unread(tx, &space, &ticket))
            .await
    }

    /// That machine may still read the package and end the space.
    pub async fn held_for_reader(&self) -> Result<HashSet<SpaceId>> {
        records::held_after(&self.store.state(), UnixTime::now())
    }

    /// From now on the move waits for that machine.
    pub async fn hold_for_reader(&self, space: &SpaceId) -> Result<()> {
        let (space, until) = (space.clone(), UnixTime::now() + HELD_FOR_READER);
        (self.store)
            .write(move |tx| records::hold_until(tx, &space, until))
            .await
    }

    /// That machine may now have the package, so the move waits for it to
    /// end the space from now on.
    pub async fn held_package_read(&self, space: &SpaceId, ticket: &MoveTicket) -> Result<()> {
        let (space, ticket) = (space.clone(), ticket.clone());
        let until = UnixTime::now() + HELD_FOR_READER;
        (self.store)
            .write(move |tx| records::read_whole(tx, &space, &ticket, until))
            .await
    }

    /// Only a move recorded in its first phase. None when no move of the
    /// space is recorded; any other recorded move is refused.
    async fn resumed_move(
        &self,
        space: &Space,
        packing: &MovePacking,
    ) -> Result<Option<MoveRecord>> {
        match self.move_record(&space.id).await? {
            None => Ok(None),
            Some(recorded)
                if packing.again
                    && recorded.phase == MovePhase::Packing
                    && recorded.ticket == packing.ticket =>
            {
                Ok(Some(recorded))
            }
            Some(_) => Err(move_in_progress(space).into()),
        }
    }

    /// Records the stopped work they saved so far, before any agent stops.
    async fn record_space_move(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        packing: &MovePacking,
    ) -> Result<MoveRecord> {
        let MovePacking {
            unsaved,
            destination,
            carrying,
            ..
        } = packing;
        let carried = self.carried_by(daemon, &space.id, carrying).await?;
        let mut saved_before = StoppedExecutions::new();
        for moving in std::iter::once(space).chain(&carried) {
            shoal_protocol::target_checks::LifecycleEvent::Move { again: false }
                .judge(moving)
                .require()?;
            let saved = daemon
                .agents()
                .saved_executions(&SpaceSelector::id(&moving.id))
                .await?;
            let ids = saved.into_iter().collect();
            saved_before.insert(moving.id.clone(), ids);
        }
        let record = MoveRecord {
            space: space.id.clone(),
            destination: destination.clone(),
            ticket: packing.ticket.clone(),
            carrying: carrying.clone(),
            unsaved: unsaved.clone(),
            phase: MovePhase::Packing,
            checkpoints: Default::default(),
            saved_before,
        };
        let moved = self.recorded_move_takes(daemon, &record).await?;
        let names = self.space_names(daemon).await?;
        let (recorded, pool) = (record.clone(), self.records.clone());
        (self.store)
            .write(move |tx| {
                let state = tx.state();
                // A recording run again would replace one of them, and its
                // start would then run here as well as where it moved.
                for moving in recorded.saved_before.keys() {
                    crate::spaces::pooled::ensure_staying(&state, &*pool, moving)?;
                    require_move_source(&state, moving)?;
                }
                // Checked in the write that takes the spaces, after which
                // the queue refuses a new wait for them.
                crate::moves::refuse_parted_waits(&state, &*pool, &moved, &names)?;
                records::insert(tx, &recorded)
            })
            .await?;
        Ok(record)
    }

    /// The recorded move of `id` that `ticket` names, refusing another, as
    /// one that started after a restart's finisher ended the move `ticket`
    /// names.
    pub async fn ticketed_move(&self, id: &SpaceId, ticket: &MoveTicket) -> Result<MoveRecord> {
        let record = self.recorded_move(id).await?;
        if record.ticket != *ticket {
            let message = format!(
                "the move of space {id} this step belongs to ended, and a later one is under way"
            );
            return Err(Refusal::new(Reason::MoveInProgress, message).into());
        }
        Ok(record)
    }

    pub async fn recorded_move(&self, id: &SpaceId) -> Result<MoveRecord> {
        (self.move_record(id).await?)
            .with_context(|| format!("no move of space {id} is in progress"))
    }

    pub async fn move_record(&self, id: &SpaceId) -> Result<Option<MoveRecord>> {
        let space = id.clone();
        records::read(&self.store.state(), &space)
    }

    async fn end_delivered(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        record: &MoveRecord,
    ) -> Result<RemovalResult> {
        let carried = self.carried_by(daemon, &space.id, &record.carrying).await?;
        let exported = &record.checkpoints;
        for below in &carried {
            self.ensure_moved_unchanged(daemon, below, exported).await?;
        }
        let unsaved = record.unsaved.clone();
        let moved =
            (self.moved_work(daemon, space, unsaved, exported.get(&space.id).copied())).await?;
        for handed in std::iter::once(space).chain(&carried) {
            daemon.assignees().hand_over_assignees(&handed.id).await?;
        }
        let leaving = (&record.carrying, &record.destination);
        self.leave_uncarried(daemon, space, &carried, leaving)
            .await?;
        let inspection = InspectionPolicy::GitOnly;
        let removal =
            self.remove_packaged(daemon, space, &carried, moved, inspection, Some(exported));
        let removed = removal.await;
        self.attach_behind(space, &carried).await;
        removed
    }

    /// Also deletes the package it delivers to another machine from here,
    /// unless a later move of the space took its place. Returns whether the
    /// move waited for the turn of its space's agent. The caller holds the
    /// move's claim, so no later move starts once the space ended with this
    /// one.
    async fn forget_move(&self, record: &MoveRecord) -> bool {
        (self.retiring_after_moves.lock().unwrap())
            .retain(|space| !record.saved_before.contains_key(space));
        let (space, ticket) = (record.space.clone(), record.ticket.clone());
        let forgotten = (self.store).write(move |tx| records::forget(tx, &space, &ticket));
        let after_turn = match forgotten.await {
            Ok(records::Forgotten::Ended { after_turn }) => after_turn,
            Ok(records::Forgotten::Absent) => false,
            // A later move of the space, whose package it is now, stays.
            Ok(records::Forgotten::Replaced) => return false,
            Err(error) => {
                crate::log!("forget the move of {}: {error:#}", record.space);
                return false;
            }
        };
        if record.destination.stages_package() {
            let name = crate::transfer::package_name(&record.space);
            let _ = std::fs::remove_file(self.paths.move_packages().join(name));
        }
        after_turn
    }

    /// Creates the directory of packages delivered from here.
    fn move_package(&self, id: &SpaceId, destination: &MoveDestination) -> Result<PathBuf> {
        let staging = self.paths.move_packages();
        if destination.stages_package() {
            std::fs::create_dir_all(&staging)
                .with_context(|| format!("create {}", staging.display()))?;
        }
        Ok(destination.package(id, &staging))
    }

    /// Records every agent as stopped there, as the removal would record
    /// them now: each workspace at a new checkpoint.
    async fn prepare_moving(
        &self,
        daemon: &dyn Daemon,
        space: Space,
        carrying: &Carrying,
    ) -> Result<Prepared> {
        let carried = self.carried_by(daemon, &space.id, carrying).await?;
        carried::ensure_packable(&space, &carried)?;
        let moving: Vec<SpaceId> = (std::iter::once(&space).chain(&carried))
            .map(|moving| moving.id.clone())
            .collect();
        daemon.reviews().ensure_no_review_written(&moving).await?;
        // Each one's own config may describe its agents, and goes with it.
        let settings = self
            .agent_settings_of(daemon, std::iter::once(&space).chain(&carried))
            .await;
        // Every agent stops before a checkpoint, since a chat may work in a
        // workspace's worktree.
        for moving in std::iter::once(&space).chain(&carried) {
            (daemon
                .agents()
                .stop_space(&SpaceSelector::id(&moving.id), StopRequest::moving()))
            .await?;
        }
        let record = self.moving_record(daemon, &space).await?;
        let mut records = Vec::new();
        for below in &carried {
            records.push(self.moving_record(daemon, below).await?);
        }
        Prepared::of(daemon, record, records, settings).await
    }
}

/// What the agent that asked for a move after its turn hears once the
/// move's end here came out as `ended`: why its space, which arrived there,
/// did not end here. Nothing for a move that did not wait for a turn.
fn unended_message(ended: &Result<RemovalResult>, after_turn: bool) -> Option<String> {
    match (ended, after_turn) {
        (Err(error), true) => Some(format!(
            "Your space arrived on the other machine, but did not end here: {error:#}"
        )),
        _ => None,
    }
}

fn move_in_progress(space: &Space) -> Refusal {
    Refusal::new(
        Reason::MoveInProgress,
        format!(
            "a move of {} is recorded; Shoal finishes it, then it can move again",
            space.name
        ),
    )
}

fn require_move_source(state: &shoal_store::State, id: &SpaceId) -> Result<()> {
    use shoal_store::spaces;
    if spaces::is_chat(state, id) {
        return Ok(());
    }
    let workspace =
        spaces::workspace_row(state, id).with_context(|| format!("no workspace {id}"))?;
    if shoal_protocol::target_checks::lifecycle::reservable(workspace.state, false) {
        return Ok(());
    }
    let space = spaces::space(state, id).with_context(|| format!("no space {id}"))?;
    Err(shoal_protocol::target_checks::not_ready(
        space.number.unwrap_or_default(),
        id,
        &space.record.name,
        workspace.state,
    ))
}

#[cfg(test)]
mod tests;
