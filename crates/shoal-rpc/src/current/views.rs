use shoal_client::{connection::Daemon, view_paths::ViewPlace};
use shoal_protocol::space_names::SpaceSelector;

use super::{here, repository_selector, space};
use crate::session::Context;

/// The place of a view: the space `space` names, else the one the client
/// runs in, and the registered repository `repository` names.
pub(crate) async fn view_place<D: Daemon>(
    context: &Context<D>,
    named_space: Option<SpaceSelector>,
    named_repository: Option<String>,
) -> anyhow::Result<ViewPlace> {
    let space = match named_space {
        Some(named) => Some(space(context, named).await?),
        None => here(context).await?,
    };
    let repository = match named_repository {
        Some(named) => Some(repository_selector(context, &named).await?),
        None => None,
    };
    Ok(ViewPlace {
        space,
        repository,
        directory: context.directory().map(ToOwned::to_owned),
    })
}
