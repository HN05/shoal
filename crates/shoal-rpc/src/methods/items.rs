use schemars::JsonSchema;
use serde::Deserialize;
use shoal_client::{connection::Daemon, items};
use shoal_protocol::{
    forge::items::{link::ItemKind, reference::ItemInput},
    links::{Linked, Unlinked, issue::Claim},
    model::Relation,
    protocol::{ErrorCode, RepoTarget},
    space_names::SpaceSelector,
};

use super::links::{self, Items};
use crate::{
    current,
    declaration::{Declaration, Effect, Method},
    session::Context,
};

pub mod changes;
pub mod listing;
pub mod reading;

/// An issue or PR a request acts on, and where it acts.
pub(crate) struct Acted {
    pub target: RepoTarget,
    pub kind: ItemKind,
    pub item: ItemInput,
}

/// The issue or PR `text` names, as [`current::item_input`] takes it,
/// acted on where [`current::repo_target`] finds from `space` and
/// `repository`; a CI run fails with `invalid_target`.
pub(crate) async fn issue_or_pr<D: Daemon>(
    context: &Context<D>,
    text: &str,
    space: Option<SpaceSelector>,
    repository: Option<String>,
) -> anyhow::Result<Acted> {
    let (kind, item) = issue_or_pr_input(context, text).await?;
    let target = current::repo_target(context, space, repository, Some(&item)).await?;
    Ok(Acted { target, kind, item })
}

/// The issue or PR `text` names, as [`current::item_input`] takes it; a CI
/// run fails with `invalid_target`.
pub(crate) async fn issue_or_pr_input<D: Daemon>(
    context: &Context<D>,
    text: &str,
) -> anyhow::Result<(ItemKind, ItemInput)> {
    let (kind, item) = current::item_input(context, text).await?;
    let Some(kind) = kind.item() else {
        let message = format!("{text} names a CI run, where an issue or PR belongs");
        return Err(current::invalid(message));
    };
    Ok((kind, item))
}

/// Link an issue, PR or CI run to a space as `relation`: `assigned` for its
/// own work, `opened` for one it created another way, or `related`; the
/// space `space`, else the caller's own. An issue another space works is
/// refused unless `share` assigns it to both.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Link {
    /// The item's URL, its selector such as `pr12` or `r3/i42`, or `pr.`
    /// for the PR of the client's working directory.
    pub item: String,
    pub relation: Relation,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    #[serde(default)]
    pub share: bool,
}

impl Declaration for Link {
    const NAME: &'static str = "shoal/items/link";
    const CLIENT: Option<&'static str> = Some("shoal_client::items::link");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("item");
    const ERRORS: &'static [ErrorCode] = &[
        ErrorCode::NotFound,
        ErrorCode::ScopeDenied,
        ErrorCode::IssueWorked,
    ];
    type Result = Linked;
}

impl Method for Link {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Linked> {
        let space = current::own_space(context, self.space).await?;
        let url = current::item(context, &self.item, Some(&space)).await?;
        let kind = url.kind();
        let claim = Claim::confirmed(self.share);
        items::link(
            space,
            (self.relation, kind),
            ItemInput::Url(url),
            None,
            claim,
        )
        .send(&context.daemon)
        .await
    }
}

/// Unlink a space's items of `relation`: those `items` selects, else all
/// of that relation; the space `space`, else the caller's own.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Unlink {
    pub relation: Relation,
    #[serde(default)]
    pub items: Option<Items>,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for Unlink {
    const NAME: &'static str = "shoal/items/unlink";
    const CLIENT: Option<&'static str> = Some("shoal_client::items::unlink");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("relation");
    const ERRORS: &'static [ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];
    type Result = Unlinked;
}

impl Method for Unlink {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Unlinked> {
        let space = current::own_space(context, self.space).await?;
        let selection = links::selection(context, self.items, &space).await?;
        items::unlink(space, self.relation, selection.kind, selection.input)
            .send(&context.daemon)
            .await
    }
}
