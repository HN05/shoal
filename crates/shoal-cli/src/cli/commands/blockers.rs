use anyhow::{Result, bail};
use shoal_protocol::forge::items::reference::ItemInput;
use shoal_protocol::progress::{Blocker, NamedBlocker};
use shoal_protocol::space_names::SpaceSelector;

use crate::cli::{context::Context, ui};

pub(super) async fn named(ctx: &Context, text: String) -> Result<NamedBlocker> {
    NamedBlocker::parse(&current_text(ctx, text).await?)
}

async fn current_text(ctx: &Context, text: String) -> Result<String> {
    let directory = ui::current_directory()?;
    crate::client::blockers::current_text(&ctx.paths, text, directory).await
}

/// The blocker `named` names, in the repository of `space`, else of the
/// caller's own space.
pub(super) async fn resolved(
    ctx: &Context,
    named: NamedBlocker,
    space: Option<&SpaceSelector>,
) -> Result<Blocker> {
    crate::client::blockers::resolved(&ctx.paths, named, space.cloned()).await
}

/// Each blocker a launch's `--add-blocker` names, as the text the launch
/// carries. A selector that names its repository becomes the item's URL;
/// the daemon resolves one without it in the launch's repository.
pub(super) async fn resolved_texts(ctx: &Context, named: Vec<String>) -> Result<Vec<String>> {
    let mut texts = Vec::new();
    for text in named {
        let text = current_text(ctx, text).await?;
        texts.push(match NamedBlocker::parse(&text)? {
            NamedBlocker::Resolve(selector) if selector.owner_number().is_none() => text,
            NamedBlocker::Blocker(_) => text,
            named => match resolved(ctx, named, None).await? {
                Blocker::Issue(ItemInput::Url(url)) | Blocker::Pr(url) | Blocker::CiRun(url) => {
                    url.to_string()
                }
                blocker => bail!("{text} resolved to {blocker:?}"),
            },
        });
    }
    Ok(texts)
}
