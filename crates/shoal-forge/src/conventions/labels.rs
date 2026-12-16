use anyhow::Result;
use serde_json::Value;

use crate::{
    capability::CapabilityRequests,
    conventions::{Conventions, Label},
    transport::account::Account,
};
use shoal_forge_types::{ForgeRepo, capability::Capability, conventions::labels::LabelSource};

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
        self.require(Capability::Labels)?;
        // Boxed so a forge's further reads, such as a Forgejo organization's
        // labels, do not grow the future of every action that checks labels.
        let listed = Box::pin(self.kind().labels(self, account)).await?;
        Ok(listed
            .iter()
            .filter_map(|listed| self.label(listed))
            .collect())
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
