//! Moves the daemon runs as operations, so a move goes on when its caller
//! goes. See `docs/design/moves.md`.
use crate::Spaces;
use crate::daemon::{Daemon, Records};
use anyhow::{Result, ensure};

use shoal_daemon_base::claims::{self, Claim, ClaimKind, Wanted};
use shoal_ids::space_ids::SpaceId;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::{sync::Arc, time::Duration};

use super::{hub_moves::moves_without_permission, log, notifications::AlertKind, scope::Caller};
use crate::protocol::operations::{Ended, Outcome};
use crate::refusal::{Reason, Refusal};
use crate::transfer::{Carrying, DeferredMove, MoveDestination, MoveOrder, MoveRecord, MoveReport};
use shoal_protocol::{model::Located, space_names::SpaceSelector};
use shoal_store::State;

mod steps;
mod waits;
mod workers;
pub use steps::{MoveStep, WorkerSteps};
pub use waits::{SpaceWait, WaitedFor};
pub use workers::carry_move;

const INTERRUPTED_MOVES_INTERVAL: Duration = Duration::from_secs(60);

/// Refuses a move of the `moved` spaces that would clear a queued agent's
/// wait, as [`waits::parted`] decides, naming each space by `names`.
pub(crate) fn refuse_parted_waits(
    state: &State,
    records: &dyn Records,
    moved: &HashSet<SpaceId>,
    names: &HashMap<SpaceId, String>,
) -> Result<()> {
    let waits = records.queue().space_waits(state);
    let name = |id: &SpaceId| names.get(id).cloned().unwrap_or_else(|| id.to_string());
    waits::ensure_none_parted(&waits::parted(moved, waits), name)
}

/// The spaces the claim of a move's step on `space` holds, which its order
/// names; none without such a claim.
fn ordered_with(state: &State, space: &SpaceId) -> Vec<SpaceId> {
    let Some(claim) = claims::records::holder(state, ClaimKind::OperationStep, space.as_str())
    else {
        return Vec::new();
    };
    let subjects = claims::records::subjects(state, claim);
    subjects.into_iter().map(SpaceId::from).collect()
}

/// Runs at startup and then every [`INTERRUPTED_MOVES_INTERVAL`].
pub async fn finish_interrupted(daemon: Arc<dyn Daemon>) {
    loop {
        {
            let _pass = daemon.spaces().gates.background_pass().await;
            let finished = daemon.spaces().finish_interrupted_moves(&*daemon);
            if let Err(error) = daemon
                .spaces()
                .slow_record
                .pass("interrupted moves", finished)
                .await
            {
                log!("finishing interrupted moves: {error:#}");
            }
        }
        tokio::time::sleep(INTERRUPTED_MOVES_INTERVAL).await;
    }
}

impl Spaces {
    /// The worker acts with `caller`'s scope. Every space the move takes must
    /// be here, live or removed: a space another machine has refuses it,
    /// naming that space, which the hub forwards it for. So does a joined
    /// destination that is this machine or offline. A move to a joined
    /// machine that would stop `caller`'s agent waits for its turn to end.
    pub async fn start_move(
        &self,
        daemon: &dyn Daemon,
        mut order: MoveOrder,
        env: Option<BTreeMap<String, String>>,
        caller: &Caller,
    ) -> Result<MoveStart> {
        ensure!(!order.spaces.is_empty(), "a move takes at least one space");
        for ordered in &order.spaces {
            self.ensure_movable(daemon, ordered, &order.destination)
                .await?;
        }
        self.ensure_waits_stay(daemon, &order).await?;
        if let MoveDestination::Machine(destination) = &mut order.destination {
            let machine = self
                .receiving_machine(daemon, destination.selector())
                .await?;
            destination.member = Some(machine.id);
            if self.move_stops_caller(daemon, caller, &order).await? {
                return Ok(MoveStart::AfterTurn(
                    self.move_after_turn(caller, order).await?,
                ));
            }
        }
        match self.spawn_claiming(order, env, caller).await? {
            Some(started) => Ok(MoveStart::Started(started)),
            None => Err(Refusal::new(
                Reason::MoveInProgress,
                "another move of these spaces, or a read of a package one of them holds, is under way; Shoal finishes it first",
            )
            .into()),
        }
    }

    /// The step of a worker that packs a move, which this daemon run
    /// started and still runs, under the claim of its move's spaces. Refuses
    /// any other, as one that a worker of an earlier run asks for after a
    /// restart: the daemon finishes a move a restart cut off itself, and a
    /// later move's claim is no other worker's.
    pub async fn packing_step(&self, selector: &SpaceSelector, worker: &str) -> Result<MoveStep> {
        let space = self.space(selector).await?;
        let step = self.worker_step(worker).await?;
        let claimed = self
            .claims
            .is_claimed(ClaimKind::OperationStep, space.id.as_str());
        if !claimed.await? {
            let message = format!(
                "no worker of this daemon carries the move of {}; Shoal finishes it",
                space.name
            );
            return Err(Refusal::new(Reason::MoveInProgress, message).into());
        }
        Ok(step)
    }

    /// A step of a move that `worker`, which this daemon run started and
    /// still runs, asks for. Its claim stays held until the step ends,
    /// though the worker go first. Refuses any other worker, as one of an
    /// earlier run after a restart: the daemon finished that move itself,
    /// and a later move of the space may stand in its place.
    pub async fn worker_step(&self, worker: &str) -> Result<MoveStep> {
        let step = self.move_steps.enter(worker).await;
        if !self.operations.runs(worker) {
            drop(step);
            self.move_steps.forget_unheld(worker);
            let message = "no worker of this daemon carries the move; Shoal finishes it";
            return Err(Refusal::new(Reason::MoveInProgress, message).into());
        }
        Ok(MoveStep::Worker(step))
    }

    /// What carries a step of the move of `selector`: the step of the
    /// `worker` this daemon run started, or else, for the command or machine
    /// that read its package, a claim of the move's step that the caller
    /// holds until the step ends. That claim waits for the step that holds
    /// the move, such as the read that just sent the package.
    pub async fn claim_step(
        &self,
        selector: &SpaceSelector,
        worker: Option<&str>,
    ) -> Result<MoveStep> {
        if let Some(worker) = worker {
            return self.worker_step(worker).await;
        }
        let space = self.space(selector).await?;
        let wanted = Wanted::exclusive(ClaimKind::OperationStep, [space.id.as_str()]);
        Ok(MoveStep::Claimed(self.claims.take(wanted).await?))
    }

    /// Refuses a space this machine does not run as absent, which the hub
    /// forwards to the machine that has the space, unless [`moves_here`].
    async fn ensure_movable(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        destination: &MoveDestination,
    ) -> Result<()> {
        let selector = SpaceSelector::id(id);
        let absent = match self.space(&selector).await {
            Ok(_) => return Ok(()),
            Err(absent) => absent,
        };
        let sightings = self.sightings(daemon, &selector).await;
        match moves_here(&sightings, destination) {
            true => Ok(()),
            false => Err(absent),
        }
    }

    /// The hub's answers are false when it cannot be asked.
    async fn sightings(&self, daemon: &dyn Daemon, selector: &SpaceSelector) -> Sightings {
        let running_elsewhere = matches!(
            self.space_anywhere(daemon, selector).await,
            Ok(Located::Elsewhere { .. })
        );
        let removed_here = self.removed_space(selector).await.is_ok();
        let kept_elsewhere = matches!(daemon.hub().record_keeper(selector).await, Ok(Some(_)));
        Sightings {
            running_elsewhere,
            removed_here,
            kept_elsewhere,
        }
    }

    /// Refuses a move that would part a queued agent from the work it waits
    /// for, as [`waits::parted`] decides. A copy parts nothing.
    pub(crate) async fn ensure_waits_stay(
        &self,
        daemon: &dyn Daemon,
        order: &MoveOrder,
    ) -> Result<()> {
        if order.keep {
            return Ok(());
        }
        let carrying = order.carrying();
        let moved = self.moved_spaces(daemon, &order.spaces, &carrying).await?;
        let names = self.space_names(daemon).await?;
        refuse_parted_waits(&self.store.state(), &*self.records, &moved, &names)
    }

    /// The spaces the move that records `record` takes: those the claim of
    /// its step holds, which its order names, the spaces each carries, and
    /// those `record` takes.
    pub(crate) async fn recorded_move_takes(
        &self,
        daemon: &dyn Daemon,
        record: &MoveRecord,
    ) -> Result<HashSet<SpaceId>> {
        let space = record.space.clone();
        let ordered = ordered_with(&self.store.state(), &space);
        let mut moved = self
            .moved_spaces(daemon, &ordered, &record.carrying)
            .await?;
        let recorded = std::iter::once(&record.space).chain(record.saved_before.keys());
        moved.extend(recorded.cloned());
        Ok(moved)
    }

    /// The spaces a move of `spaces` takes: those and the spaces each
    /// carries.
    pub(crate) async fn moved_spaces(
        &self,
        daemon: &dyn Daemon,
        spaces: &[SpaceId],
        carrying: &Carrying,
    ) -> Result<HashSet<SpaceId>> {
        let mut moved = HashSet::new();
        for id in spaces {
            let carried = self.carried_by(daemon, id, carrying).await?;
            moved.extend(carried.into_iter().map(|space| space.id));
            moved.insert(id.clone());
        }
        Ok(moved)
    }

    /// Each present space's name, by its ID.
    pub(crate) async fn space_names(
        &self,
        daemon: &dyn Daemon,
    ) -> Result<HashMap<SpaceId, String>> {
        let spaces = self.present_spaces(daemon).await?;
        Ok((spaces.into_iter())
            .map(|space| (space.id, space.name.to_string()))
            .collect())
    }

    /// Finishes each move under way that no claim carries, as one whose
    /// worker went or a restart released, unless the machine or command
    /// that reads its package may still read it. Links the spaces a
    /// finished move left here below their parent again where the daemon
    /// stopped first. Starts again the moves that waited for an agent's turn
    /// whose worker a restart cut off, and deletes the copies' packages no
    /// machine came to read.
    pub async fn finish_interrupted_moves(&self, daemon: &dyn Daemon) -> Result<()> {
        self.attach_settled_behind(daemon).await?;
        self.restart_moves_cut_off(daemon).await?;
        if let Err(error) = self.forget_unread_copies().await {
            log!("deleting the copies no machine read: {error:#}");
        }
        for record in self.recorded_moves().await? {
            let space = record.space.clone();
            let Some(claim) = self.claim_move(std::slice::from_ref(&space)).await? else {
                continue;
            };
            // Read again under the claim: a step that held it meanwhile,
            // such as a read of a held package, may have moved the move on.
            let Some(record) = self.move_record(&space).await? else {
                continue;
            };
            if self.held_for_reader().await?.contains(&space) {
                continue;
            }
            self.start_finisher(claim, record).await?;
            log!("finishing the move of {space}, which no worker carries");
        }
        Ok(())
    }

    /// An exclusive claim of a move's step on each of `spaces`; none while
    /// another step holds one of them.
    pub(crate) async fn claim_move(&self, spaces: &[SpaceId]) -> Result<Option<Claim>> {
        let wanted =
            Wanted::exclusive(ClaimKind::OperationStep, spaces.iter().map(SpaceId::as_str));
        self.claims.try_take(wanted).await
    }

    pub async fn tell_finished_move(&self, daemon: &dyn Daemon, ended: &Ended) {
        let messages = match ended {
            Ended::Succeeded(outcome) => match outcome.as_ref() {
                Outcome::Moved(report) => finished_moves(report),
                _ => Vec::new(),
            },
            Ended::Failed(failure) => vec![format!(
                "A move that stopped when its worker went could not finish: {}",
                failure.message().unwrap_or("its worker failed")
            )],
        };
        for message in messages {
            daemon
                .coordination()
                .notify(
                    daemon.coordination_daemon(),
                    None,
                    AlertKind::MoveFinished,
                    message,
                )
                .await;
        }
    }

    /// Refuses a space the caller's scope does not reach. A move to a joined
    /// machine follows [`Self::authorize_joined_move`], any other the
    /// `admin` permission. A move another machine sent only holds the
    /// packages for that machine, which writes them where its caller named:
    /// a file, or a host `ssh` reaches, here lies outside the hub's trust.
    pub async fn authorize_move(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        order: &MoveOrder,
    ) -> Result<()> {
        if moves_without_permission(caller, order) {
            return self
                .authorize_joined_move(daemon, caller, &order.spaces)
                .await;
        }
        ensure!(
            caller.vouched.is_none() || order.destination == MoveDestination::Held,
            "a move another machine sends only holds its packages for that machine"
        );
        let spaces = self
            .reached_move_spaces(daemon, caller, &order.spaces)
            .await?;
        let repository = spaces
            .into_iter()
            .find_map(|space| space.repository_id().cloned());
        daemon
            .coordination()
            .administer(daemon.coordination_daemon(), caller, order, repository)
            .await
    }
}

pub enum MoveStart {
    Started(String),
    /// Once the turn of the agent the move would stop ends.
    AfterTurn(DeferredMove),
}

/// Each space that ended here, and each that could not move.
fn finished_moves(report: &MoveReport) -> Vec<String> {
    let moved = (report.moved.iter()).map(|moved| {
        format!(
            "Finished moving {}, which stopped when its worker went; it ended here",
            moved.name
        )
    });
    let failed = (report.failed.iter()).map(|failed| {
        format!(
            "The move of {}, which stopped when its worker went, did not finish: {}",
            failed.name, failed.error
        )
    });
    moved.chain(failed).collect()
}

/// Where a move finds a space that this machine does not run.
struct Sightings {
    running_elsewhere: bool,
    removed_here: bool,
    /// Another machine keeps the space's removal record.
    kept_elsewhere: bool,
}

/// A machine that runs the space comes before a removal record here, which
/// this machine keeps once another one took the space over. A move to a
/// file also takes a space another joined machine runs or keeps the record
/// of: this machine's worker reads its package from there.
fn moves_here(sightings: &Sightings, destination: &MoveDestination) -> bool {
    if sightings.running_elsewhere || (sightings.kept_elsewhere && !sightings.removed_here) {
        return destination_reads_from_elsewhere(destination);
    }
    sightings.removed_here
}

fn destination_reads_from_elsewhere(destination: &MoveDestination) -> bool {
    match destination {
        MoveDestination::File { .. }
        | MoveDestination::Directory { .. }
        | MoveDestination::Client { .. } => true,
        MoveDestination::Held | MoveDestination::Machine(_) | MoveDestination::Ssh(_) => false,
    }
}

#[cfg(test)]
mod tests;
