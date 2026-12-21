use anyhow::{Context as _, Result};
use shoal_protocol::{
    hub::Member,
    model::{LocatedRemoved, RemovedSpace},
    protocol::{Body, Operation, RemovalMethod},
    space_names::SpaceSelector,
};

use crate::{Spaces, daemon::Daemon, scope::Caller};

impl Spaces {
    pub async fn locate_removed(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        caller: &Caller,
    ) -> Result<LocatedRemoved> {
        let missing = match self.restorable_space(daemon, selector).await {
            Ok(space) => {
                self.ensure_may_restore(daemon, &space, caller).await?;
                return Ok(LocatedRemoved::Here(Box::new(space)));
            }
            Err(missing) => missing,
        };
        let Ok(Some(machine)) = daemon.hub().record_keeper(selector).await else {
            return Err(missing);
        };
        let space = record_kept_on(daemon, &machine, selector, caller).await?;
        Ok(LocatedRemoved::Elsewhere {
            space: Box::new(space),
            machine: Box::new(machine),
        })
    }
}

async fn record_kept_on(
    daemon: &dyn Daemon,
    machine: &Member,
    selector: &SpaceSelector,
    caller: &Caller,
) -> Result<RemovedSpace> {
    let space = selector.clone();
    let asking = Operation::Removal(RemovalMethod::RemovedSpace {
        space,
        parent: None,
    });
    match daemon.relay().ask_machine(machine, asking, caller).await? {
        Body::RemovedSpaces(spaces) => (spaces.into_iter().next()).with_context(|| {
            format!(
                "machine {} keeps no record of space {selector}",
                machine.name
            )
        }),
        body => Err(body.unexpected("RemovedSpaces")),
    }
}
