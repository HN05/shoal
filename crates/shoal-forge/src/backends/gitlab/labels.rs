use anyhow::{Context, Result};

use super::GitLab;
use crate::{
    backends::rest::list::listed_total,
    conventions::labels::{change::LabelWrites, uses::LabelCounts},
    transport::{
        account::Account,
        api::{Request, TransportRequests, encode},
    },
};
use shoal_forge_types::{
    ForgeRepo,
    conventions::labels::{LabelRefusal, uses::LabelUses},
    raw::HttpMethod,
};

impl LabelWrites for GitLab {
    fn label_edit_method(&self) -> HttpMethod {
        HttpMethod::Put
    }
}

impl LabelCounts for GitLab {
    /// Issue statistics count every open issue. Merge request lists give a
    /// total only up to 10,000.
    async fn label_uses(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        name: &str,
    ) -> Result<LabelUses> {
        if ["none", "any"].contains(&name.to_lowercase().as_str()) {
            return Err(LabelRefusal::Uncounted {
                name: name.into(),
                reason: "GitLab reads None and Any as filters rather than label names",
            }
            .into());
        }
        let label = encode(name, false);
        let statistics = format!("issues_statistics?scope=all&labels={label}");
        let read = Request::get(repo.repo_endpoint(&statistics));
        let statistics = repo.send(account, &read).await?;
        let open_issues = statistics["statistics"]["counts"]["opened"]
            .as_u64()
            .context("GitLab did not count the label's open issues")?;
        let pulls = format!("merge_requests?state=opened&labels={label}&per_page=1");
        let open_prs = listed_total(repo, account, &pulls, "x-total").await?;
        let open_prs = open_prs.ok_or_else(|| LabelRefusal::Uncounted {
            name: name.into(),
            reason: "GitLab reports no total above 10,000 merge requests",
        })?;
        Ok(LabelUses {
            open_issues,
            open_prs,
        })
    }
}
