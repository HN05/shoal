use anyhow::Result;

use crate::{
    client::connection::CommandPaths,
    forge::items::{link::LinkKind, reference::ItemInput},
    model::{LinkedItem, Relation, Workspace},
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{links::issue::Claim, space_names::SpaceSelector};

/// The workspace already exists, so a refused link only warns.
pub async fn link(paths: &CommandPaths, workspace: Workspace, pr: LinkedItem) -> Result<Workspace> {
    if !link_or_warn(paths, &workspace.id, &pr.url.into(), pr.title).await {
        return Ok(workspace);
    }
    Ok(
        crate::client::workspaces::inspect(SpaceSelector::id(&workspace.id))
            .send(paths)
            .await?
            .workspace,
    )
}

pub async fn link_or_warn(
    paths: &CommandPaths,
    id: &SpaceId,
    url: &ItemInput,
    title: Option<String>,
) -> bool {
    let space = SpaceSelector::id(id);
    let kind = (Relation::Assigned, LinkKind::Pr);
    let linking = crate::client::items::link(space, kind, url.clone(), title, Claim::Sole);
    let linked = linking.send(paths).await;
    if let Err(error) = &linked {
        eprintln!("warning: cannot link PR {url}: {error:#}");
    }
    linked.is_ok()
}
