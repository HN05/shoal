//! The items a space links that a method selects.
use schemars::JsonSchema;
use serde::Deserialize;
use shoal_client::connection::Daemon;
use shoal_protocol::{
    forge::items::{
        link::{LinkKind, Selection},
        reference::ItemInput,
    },
    space_names::SpaceSelector,
};

use crate::{current, session::Context};

/// Which of a space's linked items a method acts on; all of them without
/// one.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Items {
    /// Every linked item of one kind.
    Every { of: LinkKind },
    /// One item, by its URL, its selector such as `pr12` or `r3/i42`, or
    /// `pr.` for the PR of the client's working directory.
    One { item: String },
}

/// The selection `items` makes among the items `space` links.
pub(crate) async fn selection<D: Daemon>(
    context: &Context<D>,
    items: Option<Items>,
    space: &SpaceSelector,
) -> anyhow::Result<Selection> {
    Ok(match items {
        None => Selection::default(),
        Some(Items::Every { of }) => Selection {
            kind: Some(of),
            input: None,
        },
        Some(Items::One { item }) => {
            let url = current::item(context, &item, Some(space)).await?;
            Selection {
                kind: Some(url.kind()),
                input: Some(ItemInput::Url(url)),
            }
        }
    })
}
