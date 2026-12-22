use anyhow::{Context, Result};
use serde_json::{Value, json};

use super::GitHub;
use crate::{
    conventions::labels::{
        change::LabelWrites,
        history::{self, LabelHistory},
        uses::LabelCounts,
    },
    items::discussion::login,
    transport::{
        account::Account,
        api::{Request, TransportRequests, encode},
        backend::LoginHint,
    },
};
use shoal_forge_types::{
    ForgeRepo,
    conventions::labels::{
        Identified, LabelRefusal, change::LabelColor, history::LabelEvent, uses::LabelUses,
    },
    numbers::PullNumber,
    raw::HttpMethod,
};

const USES: &str = "query($owner: String!, $name: String!, $label: String!) { repository(owner: $owner, name: $name) { label(name: $label) { issues(states: OPEN) { totalCount } pullRequests(states: OPEN) { totalCount } } } }";

impl LabelHistory for GitHub {
    async fn label_events(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        number: PullNumber,
    ) -> Result<Vec<LabelEvent>> {
        let endpoint = repo.repo_endpoint(&format!("issues/{number}/events"));
        let events = repo.pages(account, &endpoint).await.hint_login(self)?;
        (events.iter())
            .filter_map(|event| label_event(event).transpose())
            .collect()
    }
}

fn label_event(event: &Value) -> Result<Option<LabelEvent>> {
    let added = match event["event"].as_str() {
        Some("labeled") => true,
        Some("unlabeled") => false,
        _ => return Ok(None),
    };
    history::label_event(
        &event["label"],
        added,
        login(&event["actor"]),
        &event["created_at"],
    )
}

impl LabelWrites for GitHub {
    fn label_color(&self, color: &LabelColor) -> String {
        color.digits().to_owned()
    }

    /// GitHub names a label in its path by its name.
    fn label_path(&self, label: &Identified) -> String {
        format!("labels/{}", encode(&label.label.name, false))
    }
}

impl LabelCounts for GitHub {
    /// Search finds at most 1,000 items, so the label's own connections
    /// count them; their open PRs include drafts.
    async fn label_uses(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        name: &str,
    ) -> Result<LabelUses> {
        let (owner, repository) =
            (repo.path.split_once('/')).context("GitHub repository path has no owner")?;
        let variables = json!({ "owner": owner, "name": repository, "label": name });
        let body = json!({ "query": USES, "variables": variables });
        let request = Request::new(HttpMethod::Post, "graphql".into(), Some(body)).reading();
        let response = repo.send(account, &request).await?;
        let label = &response["data"]["repository"]["label"];
        if label.is_null() {
            return Err(LabelRefusal::Missing { name: name.into() }.into());
        }
        Ok(LabelUses {
            open_issues: total(&label["issues"])?,
            open_prs: total(&label["pullRequests"])?,
        })
    }
}

fn total(connection: &Value) -> Result<u64> {
    connection["totalCount"]
        .as_u64()
        .context("GitHub did not count the label's open issues and PRs")
}

#[cfg(test)]
mod tests;
