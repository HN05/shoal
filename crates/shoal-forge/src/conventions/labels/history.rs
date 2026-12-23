use anyhow::{Context, Result};
use serde_json::Value;
use shoal_refs::CommitId;
use shoal_time::UnixTime;

use crate::{
    capability::{self, CapabilityRequests},
    conventions::Conventions,
    transport::account::Account,
};
use shoal_forge_types::{
    ForgeRepo,
    backends::ForgeKind,
    capability::{Capability, Supports},
    conventions::labels::history::{
        LabelAddition, LabelEvent, PullEvent, labelled_head, latest_addition,
    },
    numbers::PullNumber,
};

#[shoal_forge_derive::forwarded(ForgeKind, dispatch)]
pub(crate) trait LabelHistory: Supports {
    /// The labels added to and removed from `number`, oldest first.
    async fn label_events(
        &self,
        _repo: &ForgeRepo,
        _account: &Account,
        _number: PullNumber,
    ) -> Result<Vec<LabelEvent>> {
        Err(capability::unsupported(self, Capability::LabelEvents))
    }

    /// The labels added to and removed from `number` and the pushes to its
    /// branch, oldest first.
    async fn pull_events(
        &self,
        _repo: &ForgeRepo,
        _account: &Account,
        _number: PullNumber,
    ) -> Result<Vec<PullEvent>> {
        Err(capability::unsupported(self, Capability::LabelHeads))
    }
}

#[shoal_forge_derive::extension(pub LabelHistoryRequests)]
impl ForgeRepo {
    /// Who last added the label `name` to `number`, unless it was removed
    /// since.
    pub async fn label_addition(
        &self,
        account: &Account,
        number: PullNumber,
        name: &str,
    ) -> Result<Option<LabelAddition>> {
        self.require(Capability::LabelEvents)?;
        let events = self.kind().label_events(self, account, number).await?;
        let fold_case = self.kind().label_names_fold_case();
        Ok(latest_addition(&events, name, fold_case))
    }

    /// The head of `number` when the label `name` was last added, while it
    /// stays; none when the history does not say. `current` is the PR's head
    /// now.
    pub async fn labelled_head(
        &self,
        account: &Account,
        number: PullNumber,
        name: &str,
        current: &CommitId,
    ) -> Result<Option<CommitId>> {
        self.require(Capability::LabelHeads)?;
        let events = self.kind().pull_events(self, account, number).await?;
        let fold_case = self.kind().label_names_fold_case();
        Ok(labelled_head(&events, name, fold_case, current))
    }
}

/// The event that `label` was added or removed, from the label and the time
/// the forge reports. An event whose label was deleted since names none.
pub(crate) fn label_event(
    label: &Value,
    added: bool,
    login: String,
    created: &Value,
) -> Result<Option<LabelEvent>> {
    let Some(name) = label["name"].as_str() else {
        return Ok(None);
    };
    let created = created.as_str().unwrap_or_default();
    let at = UnixTime::from_rfc3339(created)
        .with_context(|| format!("the forge dated a label event {created:?}"))?;
    Ok(Some(LabelEvent {
        label: name.to_owned(),
        added,
        login,
        at,
    }))
}

#[cfg(test)]
mod tests;
