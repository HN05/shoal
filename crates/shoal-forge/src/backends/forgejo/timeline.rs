use anyhow::Result;
use serde_json::Value;

use super::PAGE_SIZE;
use crate::transport::{account::Account, api::TransportRequests};
use shoal_forge_types::{ForgeRepo, items::link::ItemKind, numbers::PullNumber};

/// Forgejo cuts a timeline page before it drops review code comments from
/// it, so a short page, or a `null` one, does not end the timeline.
pub(crate) async fn timeline(
    repo: &ForgeRepo,
    account: &Account,
    kind: ItemKind,
    number: u64,
) -> Result<Vec<Value>> {
    let code_comments = match kind {
        ItemKind::Pr => code_comments(repo, account, PullNumber::new(number)).await?,
        ItemKind::Issue => 0,
    };
    let endpoint = repo.repo_endpoint(&format!("issues/{number}/timeline"));
    let mut events = Vec::new();
    let mut missing = 0;
    for page in 1.. {
        let (listed, _) = repo.read_page(account, &endpoint, page).await?;
        missing += PAGE_SIZE.saturating_sub(listed.len());
        events.extend(listed);
        if past_end(missing, code_comments) {
            break;
        }
    }
    Ok(events)
}

/// The page beyond the PR's code comments covers comments their count leaves
/// out, such as another account's pending review comments.
fn past_end(missing: usize, code_comments: usize) -> bool {
    missing >= code_comments + PAGE_SIZE
}

async fn code_comments(repo: &ForgeRepo, account: &Account, number: PullNumber) -> Result<usize> {
    let endpoint = repo.repo_endpoint(&format!("pulls/{number}/reviews"));
    let reviews = repo.pages(account, &endpoint).await?;
    Ok((reviews.iter())
        .filter_map(|review| review["comments_count"].as_u64())
        .filter_map(|count| usize::try_from(count).ok())
        .sum())
}

#[cfg(test)]
mod tests;
