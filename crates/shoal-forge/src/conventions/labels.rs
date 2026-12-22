pub mod change;
pub mod deletion;
pub mod history;
pub(crate) mod uses;

use anyhow::Result;
use serde_json::Value;

use crate::{
    capability::CapabilityRequests,
    conventions::{Conventions, Label},
    transport::{account::Account, api::TransportRequests},
};
use shoal_forge_types::{
    ForgeRepo,
    capability::Capability,
    conventions::labels::{Identified, LabelSource, target},
    numbers::LabelId,
};

/// A label as the forge lists it. Forgejo marks an organization's labels only
/// by the list that holds them, so the source travels with the label.
pub(crate) struct Listed {
    pub(crate) label: Value,
    pub(crate) source: LabelSource,
}

#[shoal_forge_derive::extension(pub LabelRequests, pub(crate) LabelSteps)]
impl ForgeRepo {
    /// The labels the repository's issues and PRs can take: its own, and
    /// those of the organization or group that owns it.
    pub async fn labels(&self, account: &Account) -> Result<Vec<Label>> {
        let listed = self.listed_labels(account).await?;
        Ok(listed
            .iter()
            .filter_map(|listed| self.label(listed))
            .collect())
    }

    /// The repository's own label that a change of `name` targets, under the
    /// forge's rules for matching names.
    pub async fn label_target(&self, account: &Account, name: &str) -> Result<Identified> {
        let labels = self.identified_labels(account).await?;
        Ok(target(&labels, name, self.kind().label_names_fold_case())?)
    }

    async fn identified_labels(&self, account: &Account) -> Result<Vec<Identified>> {
        let listed = self.listed_labels(account).await?;
        Ok(listed
            .iter()
            .filter_map(|listed| self.identified(listed))
            .collect())
    }

    async fn listed_labels(&self, account: &Account) -> Result<Vec<Listed>> {
        self.require(Capability::Labels)?;
        // Boxed so a forge's further reads, such as a Forgejo organization's
        // labels, do not grow the future of every action that checks labels.
        Box::pin(self.kind().labels(self, account)).await
    }

    fn identified(&self, listed: &Listed) -> Option<Identified> {
        Some(Identified {
            id: LabelId::new(listed.label["id"].as_u64()?),
            label: self.label(listed)?,
        })
    }

    /// A forge that validates a remembered read by its modification time,
    /// to the second, could confirm the list read in the second of a change.
    fn forget_labels(&self, account: &Account) {
        let list = format!("{}/{}", self.host, self.repo_endpoint("labels"));
        account.memory().forget_under(&list);
    }

    fn label(&self, listed: &Listed) -> Option<Label> {
        let label = &listed.label;
        let name = label["name"].as_str()?.to_owned();
        let exclusive = self.kind().exclusive_label(&name, label);
        Some(Label {
            description: label["description"].as_str().unwrap_or_default().to_owned(),
            color: color(&label["color"]),
            name,
            exclusive,
            source: listed.source,
        })
    }
}

/// GitLab writes a color as `#rrggbb`, GitHub and Forgejo without the `#`.
fn color(color: &Value) -> String {
    match color.as_str().unwrap_or_default().trim_start_matches('#') {
        "" => String::new(),
        hex => format!("#{}", hex.to_ascii_lowercase()),
    }
}

#[cfg(test)]
mod tests;
