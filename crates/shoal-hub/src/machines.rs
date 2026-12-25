use anyhow::Result;
use shoal_ids::member_ids::MemberId;
use shoal_protocol::hub::{
    Location, MachineSelector, Member, SelectedMachine, directory::named_member,
};

use crate::{
    Hub,
    daemon::Daemon,
    refusal::{Reason, Refusal},
};

pub struct Named {
    pub machine: Member,
    pub own: bool,
}

/// The machines that selectors and `--machine` name.
enum Selectable {
    /// The machines of the network, as far as this machine knows them.
    Network {
        here: MemberId,
        machines: Vec<Member>,
    },
    /// This machine, which joined no network, so no number names it.
    Alone(Box<Member>),
}

impl Selectable {
    fn named(self, named: &str) -> Result<Named> {
        match self {
            Self::Network { here, machines } => {
                let machine = named_member(&machines, named).map_err(not_found)?.clone();
                let own = machine.id == here;
                Ok(Named { machine, own })
            }
            Self::Alone(machine) => {
                let numbered = shoal_selectors::Kind::Machine.digits(named).is_some();
                if numbered || named_member(std::slice::from_ref(&*machine), named).is_err() {
                    anyhow::bail!(
                        "this machine joined no network, and machines have numbers only in a network, so {named} names none; m. names this machine"
                    );
                }
                Ok(Named {
                    machine: *machine,
                    own: true,
                })
            }
        }
    }

    fn machines(self) -> Vec<Member> {
        match self {
            Self::Network { machines, .. } => machines,
            Self::Alone(machine) => vec![*machine],
        }
    }
}

impl Hub {
    pub async fn select_machine(
        &self,
        daemon: &dyn Daemon,
        selector: MachineSelector,
    ) -> Result<SelectedMachine> {
        if let MachineSelector::Named(named) = selector {
            let Named { machine, own } = self.named_machine(daemon, &named).await?;
            return Ok(SelectedMachine {
                name: machine.name,
                location: if own {
                    Location::Here
                } else {
                    Location::Other(machine.id)
                },
                online: own || machine.connected,
            });
        }
        Ok(SelectedMachine {
            name: self.machine_name(daemon).await,
            location: Location::Here,
            online: true,
        })
    }

    pub async fn named_machine(&self, daemon: &dyn Daemon, named: &str) -> Result<Named> {
        self.selectable(daemon).await?.named(named)
    }

    pub async fn joined_machines(&self, daemon: &dyn Daemon) -> Result<Vec<Member>> {
        let known = self.directory_or_known(daemon).await?;
        Ok(known
            .map(|(_, directory)| directory.machines)
            .unwrap_or_default())
    }

    /// The machines that selectors name: the network's, else this machine
    /// alone.
    pub async fn selectable_machines(&self, daemon: &dyn Daemon) -> Result<Vec<Member>> {
        Ok(self.selectable(daemon).await?.machines())
    }

    /// This machine's ID among the machines that selectors name.
    pub async fn selectable_here(&self, daemon: &dyn Daemon) -> Result<MemberId> {
        Ok(match self.this_machine(daemon).await? {
            Some(machine) => machine.id,
            None => Member::alone_id(),
        })
    }

    pub async fn other_machine(
        &self,
        daemon: &dyn Daemon,
        named: Option<&str>,
    ) -> Result<Option<Member>> {
        let Some(named) = named else {
            return Ok(None);
        };
        let Named { machine, own } = self.named_machine(daemon, named).await?;
        Ok((!own).then_some(machine))
    }

    async fn selectable(&self, daemon: &dyn Daemon) -> Result<Selectable> {
        if let Some((here, directory)) = self.directory_or_known(daemon).await? {
            let machines = directory.machines;
            return Ok(Selectable::Network { here, machines });
        }
        Ok(match self.this_machine(daemon).await? {
            Some(here) => Selectable::Network {
                here: here.id,
                machines: Vec::new(),
            },
            None => Selectable::Alone(Box::new(Member::alone(self.machine_name(daemon).await))),
        })
    }
}

fn not_found(message: impl std::fmt::Display) -> anyhow::Error {
    Refusal::new(Reason::NotFound, message).into()
}

#[cfg(test)]
mod tests;
