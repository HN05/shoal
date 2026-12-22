use schemars::JsonSchema;
use serde::Deserialize;
use shoal_client::{connection::Daemon, forge_reads};
use shoal_protocol::{
    forge::items::{
        item::Item,
        link::ItemKind,
        list::{Matching, Search, StateFilter},
    },
    protocol::ErrorCode,
    space_names::SpaceSelector,
};

use crate::{
    current,
    declaration::{Declaration, Effect, Method},
    session::Context,
};

fn both() -> Matching {
    Matching::Both
}

fn open() -> StateFilter {
    StateFilter::Open
}

fn thirty() -> usize {
    30
}

/// Issues or PRs of a repository, newest first: those whose title or
/// description matches `text`, by its words, by what it means where the
/// forge searches by meaning, or both, and that carry every label of
/// `labels`. The repository is that of the space `space`, else of the one
/// the client's working directory is in; `repository` names another: a
/// registered one by its selector, such as `r3`, or any by OWNER/NAME or a
/// URL.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct List {
    pub kind: ItemKind,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default = "both")]
    pub matching: Matching,
    /// `closed` includes merged PRs.
    #[serde(default = "open")]
    pub state: StateFilter,
    #[serde(default)]
    pub labels: Vec<String>,
    /// The login that opened the items.
    #[serde(default)]
    pub author: Option<String>,
    #[serde(default = "thirty")]
    #[schemars(range(min = 1, max = 1000))]
    pub limit: usize,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    #[serde(default)]
    pub repository: Option<String>,
}

impl Declaration for List {
    const NAME: &'static str = "shoal/items/list";
    const CLIENT: Option<&'static str> = Some("shoal_client::forge_reads::list_items");
    const EFFECT: Effect = Effect::Read;
    const TARGET: Option<&'static str> = Some("kind");
    const ERRORS: &'static [ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];
    type Result = Vec<Item>;
}

impl Method for List {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Vec<Item>> {
        let target = current::repo_target(context, self.space, self.repository, None).await?;
        let search = Search {
            state: self.state,
            labels: self.labels,
            author: self.author,
            text: self.text,
            matching: self.matching,
            limit: self.limit,
        };
        forge_reads::list_items(&context.daemon, target, self.kind, search).await
    }
}
