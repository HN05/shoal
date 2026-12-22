use anyhow::Result;
use serde_json::Value;

use super::{Forgejo, timeline::timeline};
use crate::{
    backends::rest::list::listed_total,
    conventions::labels::{
        change::LabelWrites,
        history::{self, LabelHistory},
        uses::LabelCounts,
    },
    items::discussion::login,
    transport::{account::Account, api::encode, backend::LoginHint},
};
use shoal_forge_types::{
    ForgeRepo,
    conventions::labels::{LabelRefusal, history::LabelEvent, uses::LabelUses},
    items::link::ItemKind,
    numbers::PullNumber,
};

impl LabelWrites for Forgejo {
    fn renamed_label_field(&self) -> &'static str {
        "name"
    }
}

impl LabelCounts for Forgejo {
    /// The issue list filters by the names of the repository's own labels,
    /// which it separates by commas, and lists open drafts with open PRs.
    async fn label_uses(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        name: &str,
    ) -> Result<LabelUses> {
        let uncounted = |reason| LabelRefusal::Uncounted {
            name: name.into(),
            reason,
        };
        if name.contains(',') {
            return Err(
                uncounted("Forgejo reads a comma as a separator between label names").into(),
            );
        }
        let total = async |kind| -> Result<u64> {
            let endpoint = format!(
                "issues?state=open&type={kind}&labels={}&limit=1",
                encode(name, false)
            );
            let total = listed_total(repo, account, &endpoint, "x-total-count").await?;
            Ok(total.ok_or_else(|| uncounted("Forgejo reported no total"))?)
        };
        Ok(LabelUses {
            open_issues: total("issues").await?,
            open_prs: total("pulls").await?,
        })
    }
}

impl LabelHistory for Forgejo {
    async fn label_events(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        number: PullNumber,
    ) -> Result<Vec<LabelEvent>> {
        let timeline =
            (timeline(repo, account, ItemKind::Pr, number.get()).await).hint_login(self)?;
        (timeline.iter())
            .filter_map(|event| label_event(event).transpose())
            .collect()
    }
}

/// Forgejo's timeline records a label's addition as a `label` event with the
/// body `1` and its removal with an empty body.
fn label_event(event: &Value) -> Result<Option<LabelEvent>> {
    if event["type"] != "label" {
        return Ok(None);
    }
    let added = event["body"] == "1";
    history::label_event(
        &event["label"],
        added,
        login(&event["user"]),
        &event["created_at"],
    )
}

#[cfg(test)]
mod tests;
