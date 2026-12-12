//! The other machines' spaces, as the hub lists them.
use anyhow::{Context as _, Result};
use futures_util::future::BoxFuture;
use shoal_agents::daemon::Elsewhere;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::hub::directory::{Listed, SpacesAway};
use shoal_protocol::space_names::SpaceSelector;

use crate::daemon::Manager;
use crate::daemon::scope::Caller;
use crate::protocol::{Operation, QueueMethod};
use shoal_protocol::protocol::BlockerDone;

impl Elsewhere for Manager {
    fn awaits_below_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, bool> {
        Box::pin(self.hub.awaits_below_elsewhere(self, id))
    }

    fn reached_through_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Vec<SpaceId>> {
        Box::pin(self.hub.reached_through_elsewhere(self, id))
    }

    fn reaches_other_machines(&self) -> bool {
        self.hub.reaches_other_machines(self)
    }

    fn spaces_elsewhere(&self) -> BoxFuture<'_, Result<Option<SpacesAway>>> {
        Box::pin(self.hub.spaces_away(self))
    }

    fn done_elsewhere<'a>(&'a self, listed: &'a Listed) -> BoxFuture<'a, Result<bool>> {
        Box::pin(self.done_on_its_machine(listed))
    }
}

impl Manager {
    /// What the machine that runs `listed` answers, as the user's, when
    /// asked whether it is done as a blocker.
    async fn done_on_its_machine(&self, listed: &Listed) -> Result<bool> {
        let machine = (self.hub.other_machine(self, Some(listed.machine.as_str())))
            .await?
            .with_context(|| format!("no other machine {}", listed.machine))?;
        let space = SpaceSelector::id(&listed.space.id);
        let operation = Operation::Queue(QueueMethod::BlockerDone { space });
        let asked = self
            .hub
            .ask_machine(self, &machine, operation, Caller::root());
        let answer = BlockerDone::try_from(asked.await?);
        Ok(answer
            .with_context(|| format!("machine {}", machine.name))?
            .done)
    }
}
