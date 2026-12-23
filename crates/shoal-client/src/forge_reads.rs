use std::path::Path;

use crate::forge::items::reference::ItemInput;
use anyhow::{Context, Result};
use shoal_protocol::progress::Blocker;

use crate::{
    connection::{Daemon, Prepared, PreparedPages, joined, pages, request},
    forge::{
        PullRequest,
        capability::Capabilities,
        conventions::labels::Label,
        download::Download,
        items::{
            issue::IssueDetails,
            item::Item,
            link::{ItemKind, LinkKind, Selection},
            list::Search,
            reaction::allowed::AllowedReactions,
            review::{reviewers::Reviewer, thread::Thread},
        },
        raw::RawRequest,
    },
    output::download::Written,
};
use shoal_protocol::{
    model::{MergeWarning, Selected},
    protocol::{DownloadPiece, ItemContext, ItemMethod, RepoTarget},
};

pub async fn forge_api(
    daemon: &impl Daemon,
    target: RepoTarget,
    request: RawRequest,
) -> Result<serde_json::Value> {
    let method = ItemMethod::ForgeApi { target, request };
    let pieces = pages::<String>(daemon, method).await?;
    serde_json::from_str(&pieces.concat()).context("the daemon sent invalid JSON")
}

pub async fn forge_download(
    daemon: &impl Daemon,
    target: RepoTarget,
    url: String,
) -> Result<Download> {
    let method = ItemMethod::ForgeDownload { target, url };
    let pieces = pages(daemon, method).await?;
    DownloadPiece::join(pieces)
}

/// Write `download` to `output`, replacing any file there.
pub fn save_download(output: &Path, download: Download) -> Result<Written> {
    let path =
        std::path::absolute(output).with_context(|| format!("resolve {}", output.display()))?;
    std::fs::write(&path, &download.bytes).with_context(|| format!("write {}", path.display()))?;
    Ok(Written {
        path,
        bytes: download.bytes.len(),
        content_type: download.content_type,
    })
}

pub async fn capabilities(daemon: &impl Daemon, target: RepoTarget) -> Result<Capabilities> {
    request(daemon, ItemMethod::Capabilities { target }).await
}

pub async fn reactions(daemon: &impl Daemon, target: RepoTarget) -> Result<AllowedReactions> {
    request(daemon, ItemMethod::Reactions { target }).await
}

pub async fn labels(daemon: &impl Daemon, target: RepoTarget) -> Result<Vec<Label>> {
    pages(daemon, ItemMethod::Labels { target }).await
}

pub async fn list_items(
    daemon: &impl Daemon,
    target: RepoTarget,
    kind: ItemKind,
    search: Search,
) -> Result<Vec<Item>> {
    let method = ItemMethod::ListItems {
        target,
        kind,
        search,
    };
    pages(daemon, method).await
}

/// The items `selection` names in the `target` repository: in a space's
/// own, where it may name linked ones, or elsewhere, where only a number or
/// URL selects one. With `elsewhere`, an issue, PR or CI run URL of another
/// repository selects that item.
pub async fn select_items(
    daemon: &impl Daemon,
    target: RepoTarget,
    selection: Selection,
    elsewhere: bool,
) -> Result<Selected> {
    let method = ItemMethod::SelectItems {
        target,
        selection,
        elsewhere,
    };
    request(daemon, method).await
}

/// The kind of the item numbered `number` in the `target` repository: in a
/// space's own, that of the linked item with that number, otherwise the
/// kind the forge reports.
pub fn number_kind(target: RepoTarget, number: u64) -> Prepared<LinkKind> {
    Prepared::new(ItemMethod::NumberKind { target, number })
}

/// The open issue `item` names in `context`'s repository, by number or
/// URL, reassembled from the pieces of JSON the daemon sends it in.
pub async fn issue_details(
    daemon: &impl Daemon,
    context: ItemContext,
    item: ItemInput,
) -> Result<IssueDetails> {
    let method = ItemMethod::IssueDetails {
        context,
        item,
        closed: false,
    };
    joined(daemon, method, "issue").await
}

/// [`issue_details`] of an issue in any state, such as the one a workspace
/// already has.
pub async fn linked_issue_details(
    daemon: &impl Daemon,
    context: ItemContext,
    item: ItemInput,
) -> Result<IssueDetails> {
    let method = ItemMethod::IssueDetails {
        context,
        item,
        closed: true,
    };
    joined(daemon, method, "issue").await
}

/// The open issues the forge records as blocking the issue `item` names in
/// `context`'s repository.
pub async fn issue_blockers(
    daemon: &impl Daemon,
    context: ItemContext,
    item: ItemInput,
) -> Result<Vec<Blocker>> {
    pages(daemon, ItemMethod::IssueBlockers { context, item }).await
}

pub async fn pull_request(
    daemon: &impl Daemon,
    context: ItemContext,
    item: ItemInput,
) -> Result<PullRequest> {
    request(daemon, ItemMethod::PullRequest { context, item }).await
}

pub fn reviewers(target: RepoTarget, item: Option<ItemInput>) -> PreparedPages<Reviewer> {
    PreparedPages::new(ItemMethod::Reviewers { target, item })
}

pub fn review_thread(target: RepoTarget, item: Option<ItemInput>, post: u32) -> Prepared<Thread> {
    Prepared::new(ItemMethod::ReviewThread { target, item, post })
}

/// The sensitive files merging the PR `item`, by default the linked one,
/// brings to a target that changed them too, for the caller to confirm;
/// `None` when it brings none.
pub async fn merge_warning(
    daemon: &impl Daemon,
    target: RepoTarget,
    item: Option<ItemInput>,
) -> Result<Option<MergeWarning>> {
    request(daemon, ItemMethod::MergeWarning { target, item }).await
}
