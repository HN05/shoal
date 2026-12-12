//! The source's side of a move between joined machines: the package goes
//! to the destination's daemon with the ticket its claims carry, and a move
//! whose arrival the destination could not report settles at the hub.
use crate::Spaces;
use crate::daemon::Daemon;
use crate::scope::Caller;
use anyhow::{Result, bail, ensure};
use shoal_ids::{move_tickets::MoveTicket, space_ids::SpaceId};
use shoal_protocol::{
    hub::Member,
    model::RemovedSpace,
    protocol::{Operation, RemovalMethod},
    space_names::SpaceSelector,
};

use crate::{
    time::UnixTime,
    transfer::{ImportedMove, MachineDestination, MoveDestination, MoveRecord, MoveSettled},
};

pub(super) enum Delivery<'a> {
    Live {
        id: &'a SpaceId,
        ticket: Option<&'a MoveTicket>,
    },
    Removed {
        record: &'a RemovedSpace,
        ticket: &'a MoveTicket,
    },
}

impl Spaces {
    /// Returns how the import there went. An error leaves it unknown whether
    /// that machine claimed the space.
    pub async fn deliver_move(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        ticket: &MoveTicket,
    ) -> Result<ImportedMove> {
        let space = self.space(selector).await?;
        let record = self.ticketed_move(&space.id, ticket).await?;
        let destination = machine_destination(&record)?;
        let delivery = Delivery::Live {
            id: &space.id,
            ticket: Some(&record.ticket),
        };
        self.deliver_package(daemon, destination, delivery).await
    }

    /// Returns how the import there went.
    pub async fn deliver_copy(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        destination: &MachineDestination,
    ) -> Result<ImportedMove> {
        let space = self.space(selector).await?;
        let delivery = Delivery::Live {
            id: &space.id,
            ticket: None,
        };
        self.deliver_package(daemon, destination, delivery).await
    }

    /// For a move whose arrival the destination could not report: that
    /// machine claimed the space, or now no longer can. Records the move as
    /// settling before it asks. Fails while the hub cannot be asked, which
    /// leaves it settling.
    pub async fn settle_move(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        ticket: &MoveTicket,
    ) -> Result<MoveSettled> {
        let space = self.space(selector).await?;
        let record = self.ticketed_move(&space.id, ticket).await?;
        let destination = machine_destination(&record)?;
        let (settling, recorded) = (space.id.clone(), record.ticket.clone());
        (self.store)
            .write(move |tx| crate::spaces::export::records::settling(tx, &settling, &recorded))
            .await?;
        let (machine, _) = daemon
            .machines()
            .named_machine(destination.selector())
            .await?;
        let settling = daemon
            .claims()
            .settle_move(&space.id, &machine.id, &record.ticket);
        Ok(match settling.await? {
            true => MoveSettled::Arrived,
            false => MoveSettled::Kept,
        })
    }

    /// Another one than this, which is online, as a move needs both
    /// machines.
    pub async fn receiving_machine(&self, daemon: &dyn Daemon, named: &str) -> Result<Member> {
        let (machine, own) = daemon.machines().named_machine(named).await?;
        ensure!(
            !own,
            "the spaces run on machine {}; name another machine to move them to",
            machine.name
        );
        ensure!(
            machine.connected,
            "{}, and a move needs both machines online",
            machine.offline(UnixTime::now())
        );
        Ok(machine)
    }

    pub(super) async fn deliver_package(
        &self,
        daemon: &dyn Daemon,
        destination: &MachineDestination,
        delivery: Delivery<'_>,
    ) -> Result<ImportedMove> {
        let machine = self
            .receiving_machine(daemon, destination.selector())
            .await?;
        let (id, ticket, removed) = match delivery {
            Delivery::Live { id, ticket } => {
                let parent = crate::tree::parent_id(&self.store.state(), id)?;
                self.parent_listed(daemon, &parent).await?;
                (id, ticket, false)
            }
            Delivery::Removed { record, ticket } => {
                self.parent_listed(daemon, &record.parent.id).await?;
                (&record.space_id, Some(ticket), true)
            }
        };
        let file = self.staged_package(id);
        let receive = RemovalMethod::ReceiveMove {
            ticket: ticket.cloned(),
            resume: destination.resume,
            from: daemon.machines().machine_name().await,
            removed,
        };
        let operation = Operation::Removal(receive);
        ImportedMove::try_from(
            daemon
                .relay()
                .deliver_file(&machine, operation, Caller::root(), &file)
                .await?,
        )
    }

    pub fn staged_package(&self, id: &SpaceId) -> std::path::PathBuf {
        (self.paths.move_packages()).join(crate::transfer::package_name(id))
    }

    /// Whether or not it was delivered. One left behind goes with the next
    /// move of the space.
    pub(super) fn discard_staged_package(&self, id: &SpaceId) {
        let _ = std::fs::remove_file(self.staged_package(id));
    }
}

fn machine_destination(record: &MoveRecord) -> Result<&MachineDestination> {
    match &record.destination {
        MoveDestination::Machine(destination) => Ok(destination),
        _ => bail!(
            "the move of space {} goes to no joined machine",
            record.space
        ),
    }
}
