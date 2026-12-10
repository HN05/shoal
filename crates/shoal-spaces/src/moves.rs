//! Moves the daemon runs as operations, so a move goes on when its caller
//! goes. See `docs/design/moves.md`.
use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::{Context as _, Result, ensure};
use shoal_daemon_base::claims::{Claim, ClaimId, ClaimKind, Wanted};
use shoal_ids::space_ids::SpaceId;
use std::collections::{BTreeMap, HashSet};
use std::{sync::Arc, time::Duration};

use super::{hub_moves::moves_without_permission, log, notifications::AlertKind, scope::Caller};
use crate::protocol::operations::{Ended, OperationSpec, Outcome};
use crate::refusal::{Reason, Refusal};
use crate::transfer::{DeferredMove, MoveDestination, MoveOrder, MoveReport};
use shoal_protocol::{hub::Member, model::Located, space_names::SpaceSelector};

mod steps;
mod waits;
pub use steps::{MoveStep, WorkerSteps};
pub use waits::{SpaceWait, WaitedFor};

const INTERRUPTED_MOVES_INTERVAL: Duration = Duration::from_secs(60);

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
        let spaces = order.spaces.clone();
        let spec = OperationSpec::Move {
            order: Box::new(order),
        };
        match self.spawn_claiming(&spaces, spec, env, caller).await? {
            Some(started) => Ok(MoveStart::Started(started)),
            None => Err(Refusal::new(
                Reason::MoveInProgress,
                "another move of these spaces, or a read of a package one of them holds, is under way; Shoal finishes it first",
            )
            .into()),
        }
    }

    /// Starts the worker of `spec`, which moves `spaces`, under an
    /// exclusive claim of the move's step on each of them, which it holds
    /// until the worker ends. None while another step holds one of them, as
    /// another move's worker or a read of a held package does. A restart
    /// releases the claim, and [`Self::finish_interrupted_moves`] then
    /// finishes the move from its state.
    pub(crate) async fn spawn_claiming(
        &self,
        spaces: &[SpaceId],
        spec: OperationSpec,
        env: Option<BTreeMap<String, String>>,
        caller: &Caller,
    ) -> Result<Option<String>> {
        let Some(claim) = self.claim_move(spaces).await? else {
            return Ok(None);
        };
        let started = self.spawn_under(claim, spaces, spec, (env, caller)).await?;
        Ok(Some(started))
    }

    /// Starts the worker of `spec`, which moves `spaces`, under `claim`, a
    /// claim of the move's step on them, which it holds until the worker
    /// ends.
    pub(crate) async fn spawn_under(
        &self,
        claim: Claim,
        spaces: &[SpaceId],
        spec: OperationSpec,
        (env, caller): (Option<BTreeMap<String, String>>, &Caller),
    ) -> Result<String> {
        let first = spaces
            .first()
            .context("a move takes at least one space")?
            .clone();
        let id = self.operations.spawn(first, spec, env, caller).await?;
        let carrier = claim.id();
        // Handed over before anything else can fail: the claim stays with
        // the worker, which runs from here on, until it and its steps end.
        self.release_when_ended(claim, id.clone());
        if let Err(error) = self.record_carrier(spaces, carrier).await {
            log!("the move of worker {id} records no claim: {error:#}");
        }
        Ok(id)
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

    /// Records that `claim` carries the step of the move of each of
    /// `spaces`.
    async fn record_carrier(&self, spaces: &[SpaceId], claim: ClaimId) -> Result<()> {
        let spaces = spaces.to_vec();
        (self.store)
            .write(move |tx| {
                for space in &spaces {
                    crate::spaces::export::records::carried_by(tx, space, claim)?;
                }
                Ok(())
            })
            .await
    }

    /// Releases `claim` once the worker `worker`, which it carries, ends,
    /// and each step it asked for ends too.
    fn release_when_ended(&self, claim: Claim, worker: String) {
        let (operations, steps) = (self.operations.clone(), self.move_steps.clone());
        tokio::spawn(async move {
            operations.ended(&worker).await;
            steps.drained(&worker).await;
            if let Err(error) = claim.release().await {
                log!("the claim of the move that worker {worker} ran stays: {error:#}");
            }
        });
    }

    /// A move to a file takes a space another joined machine runs or keeps
    /// the record of: this machine's worker reads its package from there. A
    /// move to another machine, or one holding its package for this
    /// machine's, goes to the machine that has the space or its record.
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
        if self.removed_space(&selector).await.is_ok() {
            return Ok(());
        }
        if *destination == MoveDestination::Held || destination.machine().is_some() {
            return Err(absent);
        }
        let Some((machine, space)) = self.other_machine_with(daemon, &selector).await else {
            return Err(absent);
        };
        match destination {
            MoveDestination::File { .. }
            | MoveDestination::Directory { .. }
            | MoveDestination::Client { .. } => Ok(()),
            _ => anyhow::bail!(
                "space {space} is on machine {}; move it to a file, or from that machine",
                machine.name
            ),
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
        let moved = self.moved_spaces(daemon, order).await?;
        let records = self.records.clone();
        let waits = (self.store)
            .read(move |db| records.queue().space_waits(db))
            .await?;
        let spaces = self.present_spaces(daemon).await?;
        let name = |id: &SpaceId| match spaces.iter().find(|space| &space.id == id) {
            Some(space) => space.name.to_string(),
            None => id.to_string(),
        };
        waits::ensure_none_parted(&waits::parted(&moved, waits), name)
    }

    /// The spaces `order` takes: those it names and those they carry.
    pub(crate) async fn moved_spaces(
        &self,
        daemon: &dyn Daemon,
        order: &MoveOrder,
    ) -> Result<HashSet<SpaceId>> {
        let carrying = order.carrying();
        let mut moved = HashSet::new();
        for id in &order.spaces {
            let carried = self.carried_by(daemon, id, &carrying).await?;
            moved.extend(carried.into_iter().map(|space| space.id));
            moved.insert(id.clone());
        }
        Ok(moved)
    }

    /// None when the hub lists neither or cannot be asked. The space comes
    /// with what a message selects it by: its number while it runs there,
    /// else its ID.
    async fn other_machine_with(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
    ) -> Option<(Member, SpaceSelector)> {
        if let Ok(Located::Elsewhere { machine, space }) =
            self.space_anywhere(daemon, selector).await
        {
            return Some((*machine, SpaceSelector::Number(space.space.number)));
        }
        let keeper = daemon.hub().record_keeper(selector).await.ok().flatten()?;
        Some((keeper, selector.clone()))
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
            let spec = OperationSpec::FinishMove {
                record: Box::new(record),
            };
            let spaces = [space.clone()];
            (self.spawn_under(claim, &spaces, spec, (None, Caller::root()))).await?;
            log!("finishing the move of {space}, which no worker carries");
        }
        Ok(())
    }

    /// An exclusive claim of a move's step on each of `spaces`; none while
    /// another step holds one of them.
    async fn claim_move(&self, spaces: &[SpaceId]) -> Result<Option<Claim>> {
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

#[cfg(test)]
mod tests;
