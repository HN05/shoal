//! A cancel of a conversion, which arrives as an event that its kind's
//! decision handles like the result of a step.
use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;

use super::decide::{Decision, Event, decide};
use super::pending::{self, Pending};
use crate::Spaces;

impl Spaces {
    /// Cancels the conversion of the space `id` when it waits for the
    /// worker operation `operation`, its new workspace's preparation, which
    /// the cancel interrupts. The relocation pass carries out the step the
    /// decision records, such as giving the chat back. Returns whether a
    /// conversion waited for it.
    pub async fn cancel_conversion_waiting_on(
        &self,
        id: &SpaceId,
        operation: &str,
    ) -> Result<bool> {
        let (space, operation) = (id.clone(), operation.to_owned());
        let decided = (self.store)
            .write(move |tx| cancel_waiting_on(tx, &space, &operation))
            .await?;
        if decided
            .as_ref()
            .is_some_and(|decided| decided.effect.is_some())
        {
            self.signals.agent_changed();
        }
        Ok(decided.is_some())
    }
}

/// Decides and records the cancel of `id`'s conversion when it waits for
/// `operation`.
fn cancel_waiting_on(tx: &Write<'_>, id: &SpaceId, operation: &str) -> Result<Option<Decision>> {
    let Some(conversion) = pending::conversion(tx, id)? else {
        return Ok(None);
    };
    let waits = match &conversion.pending {
        Pending::Workspace(to) => to.preparation.as_deref() == Some(operation),
        Pending::Chat(_) | Pending::Agent(_) => false,
    };
    if !waits {
        return Ok(None);
    }
    let decision = decide(&conversion.step, &conversion.pending, &Event::Cancel);
    pending::apply(tx, &conversion, &decision)?;
    Ok(Some(decision))
}

#[cfg(test)]
mod tests;
