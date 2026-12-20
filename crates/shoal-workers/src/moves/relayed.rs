mod consent;
mod delivery;

use shoal_protocol::reach::Question;
use std::collections::BTreeMap;

use anyhow::{Result, anyhow, bail};

use super::Steps;
use crate::{
    caller::Caller,
    client::{
        connection::CommandPaths,
        operations::{Followed, Following, MoveStarted},
    },
    protocol::operations::{Ended, Step},
};
use delivery::Reserved;
use shoal_core::transfer::{Consent, MoveDestination, MoveOrder, MoveReport};
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::hub::Member;
use shoal_protocol::model::{Located, LocatedRemoved};
use shoal_protocol::space_names::{SpaceName, SpaceSelector};

#[derive(Default)]
pub(super) struct Relays(Vec<Relay>);

struct Relay {
    member: MemberId,
    machine: String,
    spaces: Vec<Relayed>,
}

struct Relayed {
    id: SpaceId,
    name: SpaceName,
    /// A removed space's record, which stays there, moves.
    removed: bool,
}

impl Relays {
    /// None for a move to another machine.
    pub(super) async fn find(paths: &CommandPaths, order: &MoveOrder) -> Result<Self> {
        let (MoveDestination::File { .. }
        | MoveDestination::Directory { .. }
        | MoveDestination::Client { .. }) = order.destination
        else {
            return Ok(Self::default());
        };
        let present = crate::client::spaces::list(paths, Question::Control).await?;
        let mut relays = Self::default();
        for id in &order.spaces {
            if present.iter().any(|space| space.id == *id) {
                continue;
            }
            if let Some((machine, space)) = elsewhere(paths, id).await? {
                relays.add(machine, space);
            }
        }
        Ok(relays)
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn add(&mut self, machine: Member, space: Relayed) {
        match self.0.iter_mut().find(|relay| relay.member == machine.id) {
            Some(relay) => relay.spaces.push(space),
            None => self.0.push(Relay {
                member: machine.id,
                machine: machine.name,
                spaces: vec![space],
            }),
        }
    }

    fn left_here(&self, order: &MoveOrder) -> MoveOrder {
        let relayed = |id: &SpaceId| (self.0.iter()).any(|relay| relay.ids().contains(id));
        MoveOrder {
            spaces: (order.spaces.iter())
                .filter(|id| !relayed(id))
                .cloned()
                .collect(),
            ..order.clone()
        }
    }
}

/// A machine that runs the space comes before a record here, as for the daemon
/// that starts the move.
async fn elsewhere(paths: &CommandPaths, id: &SpaceId) -> Result<Option<(Member, Relayed)>> {
    let selector = SpaceSelector::id(id);
    let missing = match crate::client::spaces::locate(paths, selector.clone()).await {
        Ok(Located::Here(_)) => return Ok(None),
        Ok(Located::Elsewhere { space, machine }) => {
            let (id, name) = (space.space.id, space.space.name);
            let removed = false;
            return Ok(Some((*machine, Relayed { id, name, removed })));
        }
        Err(missing) => missing,
    };
    match crate::client::removal::locate_removed(paths, selector).await {
        Ok(LocatedRemoved::Here(_)) => Ok(None),
        Ok(LocatedRemoved::Elsewhere { space, machine }) => {
            let (id, name) = (space.space_id, space.name);
            let removed = true;
            Ok(Some((*machine, Relayed { id, name, removed })))
        }
        Err(_) => Err(missing),
    }
}

/// One machine's spaces alone go as that machine asks. Together with others,
/// they go once the caller consents to what ending all of them needs: this
/// machine's first, then each other machine's. The move goes on after one
/// fails, and prints a line for each.
pub(super) async fn run(
    caller: Caller<'_>,
    order: &MoveOrder,
    relays: Relays,
    steps: &impl Steps,
) -> Result<MoveReport> {
    let paths = caller.paths;
    let here = relays.left_here(order);
    let mut report = MoveReport::default();
    if let ([relay], true) = (relays.0.as_slice(), here.spaces.is_empty()) {
        relay
            .relay(caller, order, order.consent.clone(), steps, &mut report)
            .await?;
        super::sum_up(order, &report, relay.spaces.len() > 1);
        return Ok(report);
    }
    let planned = match here.spaces.is_empty() {
        true => Vec::new(),
        false => super::plan(paths, &here).await?,
    };
    let asked_here = super::confirmation::question(&here, &planned);
    let consents = consent::ask(paths, order, asked_here, &relays).await?;
    super::move_each(caller, &here, planned, steps, &mut report).await;
    for (relay, consent) in relays.0.iter().zip(consents) {
        let relayed = relay.relay(caller, order, consent, steps, &mut report);
        if let Err(error) = relayed.await {
            relay.failed(order, &mut report, &error);
        }
    }
    super::sum_up(order, &report, true);
    Ok(report)
}

impl Relay {
    fn ids(&self) -> Vec<SpaceId> {
        self.spaces.iter().map(|space| space.id.clone()).collect()
    }

    fn stays_there(&self, order: &MoveOrder, id: &SpaceId) -> bool {
        order.keep || (self.spaces.iter()).any(|space| space.id == *id && space.removed)
    }

    /// The relay's machine packs its spaces and holds their packages, which
    /// this machine writes to their new files. When one file cannot be created,
    /// the relay refuses before anything ends there. It ends each space there
    /// once its file holds it, unless the space stays there, as `report`
    /// records.
    async fn relay(
        &self,
        caller: Caller<'_>,
        order: &MoveOrder,
        consent: Option<Consent>,
        steps: &impl Steps,
        report: &mut MoveReport,
    ) -> Result<()> {
        let paths = caller.paths;
        steps.ensure_running()?;
        let reserved = Reserved::all(&order.destination, &self.ids())?;
        let held = MoveOrder {
            spaces: self.ids(),
            destination: MoveDestination::Held,
            consent,
            ..order.clone()
        };
        match pack_there(paths, held).await {
            Ok(packed) => {
                self.deliver_packed(caller, order, (packed, reserved), steps, report)
                    .await
            }
            Err(error) => {
                reserved.into_iter().for_each(Reserved::remove);
                return Err(error);
            }
        }
        Ok(())
    }

    fn failed(&self, order: &MoveOrder, report: &mut MoveReport, error: &anyhow::Error) {
        for space in &self.spaces {
            let failed = Err(anyhow!("{error:#}"));
            let identity = (space.id.clone(), space.name.clone());
            super::record(order, report, identity, failed);
        }
    }

    async fn deliver_packed(
        &self,
        caller: Caller<'_>,
        order: &MoveOrder,
        (packed, reserved): (MoveReport, Vec<Reserved>),
        steps: &impl Steps,
        report: &mut MoveReport,
    ) {
        let paths = caller.paths;
        for failed in packed.failed {
            let error = Err(anyhow!(failed.error));
            super::record(order, report, (failed.id, failed.name), error);
        }
        if !packed.moved.is_empty() {
            steps.reached(Step::MoveDelivering).await;
        }
        let mut moved = packed.moved;
        for file in reserved {
            let Some(index) = moved.iter().position(|moved| moved.id == file.id) else {
                file.remove();
                continue;
            };
            let packed = moved.swap_remove(index);
            let identity = (packed.id.clone(), packed.name.clone());
            let stays = self.stays_there(order, &packed.id);
            let delivered = delivery::deliver(paths, order, (packed, stays), file).await;
            super::record(order, report, identity, delivered);
        }
    }
}

async fn pack_there(paths: &CommandPaths, held: MoveOrder) -> Result<MoveReport> {
    let mut following = match Following::start_move(paths, held, BTreeMap::new()).await? {
        MoveStarted::Following(_, following) => following,
        MoveStarted::AfterTurn(_) => bail!("a move to a file stops no agent's turn"),
    };
    loop {
        match following.next().await? {
            Followed::Event(_) => {}
            Followed::Ended(Ended::Succeeded(outcome)) => return MoveReport::try_from(*outcome),
            Followed::Ended(Ended::Failed(failure)) => {
                return Err(crate::following::error(failure));
            }
        }
    }
}
