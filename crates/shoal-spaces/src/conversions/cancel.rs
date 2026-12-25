use anyhow::Result;
use shoal_daemon_base::signals::Wake;
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;

use super::decide::Event;
use super::pending::{self, Pending};
use crate::{Spaces, daemon::Daemon, follow_ups::FollowUps};

impl Spaces {
    /// The relocation pass carries out the step the decision records, such as
    /// giving the chat back.
    pub async fn cancel_conversion_waiting_on(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        operation: &str,
    ) -> Result<bool> {
        let (space, operation) = (id.clone(), operation.to_owned());
        let cancelled = (self.store)
            .write(move |tx| cancel_waiting_on(tx, &space, &operation))
            .await?;
        let Some(follow_ups) = cancelled else {
            return Ok(false);
        };
        self.follow_up(daemon, follow_ups).await?;
        Ok(true)
    }
}

fn cancel_waiting_on(tx: &Write<'_>, id: &SpaceId, operation: &str) -> Result<Option<FollowUps>> {
    let Some(conversion) = pending::conversion(&tx.state(), id)? else {
        return Ok(None);
    };
    let waits = match &conversion.pending {
        Pending::Workspace(to) => to.preparation.as_deref() == Some(operation),
        Pending::Chat(_) | Pending::Agent(_) | Pending::Directory(_) => false,
    };
    if !waits {
        return Ok(None);
    }
    let decided = pending::change(tx, id, &Event::Cancel)?;
    Ok(decided.map(|decided| match decided.effect {
        Some(_) => FollowUps::wake(Wake::Agents),
        None => FollowUps::default(),
    }))
}

#[cfg(test)]
mod tests;
