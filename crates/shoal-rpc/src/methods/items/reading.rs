//! Reading issues, PRs and CI runs as the forge reports them now.
use schemars::JsonSchema;
use serde::Deserialize;
use shoal_client::{connection::Daemon, views};
use shoal_protocol::{
    forge::items::link::Selection,
    protocol::{ErrorCode, RepoTarget},
    space_names::SpaceSelector,
    views::Viewed,
};

use super::Items;
use crate::{
    current,
    declaration::{Declaration, Effect, Method},
    session::Context,
};

fn comments() -> bool {
    true
}

/// Keep a repository-relative number until the read's repository is known.
async fn selected<D: Daemon>(
    context: &Context<D>,
    items: Option<Items>,
    space: Option<SpaceSelector>,
    repository: Option<String>,
) -> anyhow::Result<(RepoTarget, Selection)> {
    let (kind, input) = match items {
        None => (None, None),
        Some(Items::Every { of }) => (Some(of), None),
        Some(Items::One { item }) => {
            let (kind, input) = current::item_input(context, &item).await?;
            (Some(kind), Some(input))
        }
    };
    let target = current::repo_target(context, space, repository, input.as_ref()).await?;
    Ok((target, Selection { kind, input }))
}

/// The issues and PRs a selection names as the forge reports them now,
/// with their comments and reviews unless `comments` is false, the logs of
/// a PR's failed checks, and which space works on each issue. Omit
/// `items` to read all linked items. Read CI runs listed in the result's
/// `items` with `shoal/ci/run`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct View {
    #[serde(default)]
    pub items: Option<Items>,
    #[serde(default = "comments")]
    pub comments: bool,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    #[serde(default)]
    pub repository: Option<String>,
}

impl Declaration for View {
    const NAME: &'static str = "shoal/items/view";
    const CLIENT: Option<&'static str> = Some("shoal_client::views::items");
    const EFFECT: Effect = Effect::Read;
    const ERRORS: &'static [ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];
    type Result = Viewed;
}

impl Method for View {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Viewed> {
        let (target, selection) =
            selected(context, self.items, self.space, self.repository).await?;
        views::items(&context.daemon, target, selection, self.comments).await
    }
}
