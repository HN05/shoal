use anyhow::{Result, bail};
use shoal_protocol::hub::Member;

use crate::{
    Hub,
    daemon::Daemon,
    refusal::{Reason, Refusal},
};

pub struct Named {
    pub machine: Member,
    pub own: bool,
}

impl Hub {
    pub async fn named_machine(&self, daemon: &dyn Daemon, named: &str) -> Result<Named> {
        let Some((own, directory)) = self.directory_or_known(daemon).await? else {
            bail!(
                "this machine joined no network, so --machine names no other machine; leave it out"
            );
        };
        let machine = (directory.named_machine(named))
            .map_err(|message| Refusal::new(Reason::NotFound, message))?
            .clone();
        let own = machine.id == own;
        Ok(Named { machine, own })
    }

    pub async fn joined_machines(&self, daemon: &dyn Daemon) -> Result<Vec<Member>> {
        let known = self.directory_or_known(daemon).await?;
        Ok(known
            .map(|(_, directory)| directory.machines)
            .unwrap_or_default())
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
}
