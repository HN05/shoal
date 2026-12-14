use anyhow::Result;
use quay_core::removals::Removal;
use shoal_client::{connection::Connector, removal};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    removal::{RemovalChecked, UnsavedWork},
    space_names::SpaceSelector,
};

/// What removing `space` takes, with the files it deletes.
pub(crate) async fn check(connector: &Connector, space: &SpaceId) -> Result<Removal> {
    let check = removal::check(SpaceSelector::from(space.clone()), true);
    removal_of(check.send(connector).await?, space)
}

/// Fails while another lifecycle operation holds the workspace.
fn removal_of(checked: RemovalChecked, space: &SpaceId) -> Result<Removal> {
    match checked {
        RemovalChecked::Space(check) => {
            check.ensure_settled()?;
            Ok(Removal::of(&check))
        }
        RemovalChecked::Pooled(_) => Ok(Removal::of_pooled(space.clone())),
    }
}

/// Start removing `space`, as `shoal rm` does, which returns once the
/// daemon's checks pass. A start that waits in the hub's pool is taken out
/// of it at once.
pub(crate) async fn remove(
    connector: &Connector,
    space: SpaceId,
    unsaved: UnsavedWork,
    pooled: bool,
) -> Result<()> {
    let selector = SpaceSelector::from(space);
    match pooled {
        true => removal::remove(connector, selector, unsaved)
            .await
            .map(drop),
        false => removal::start(connector, selector, unsaved).await,
    }
}

#[cfg(test)]
mod tests;
