use anyhow::Result;
use shoal_daemon_base::forge_access::ForgeAccess;
use shoal_protocol::{
    forge::items::reference::ItemRef,
    progress::NamedBlocker,
    protocol::{Operation, SpaceChange, SpaceMethod},
    space_names::SpaceSelector,
};

pub(super) async fn resolve(
    forges: &ForgeAccess,
    mut change: SpaceChange,
    target: &SpaceSelector,
    origin: &str,
) -> Result<serde_json::Value> {
    let repository = forges.forge(origin).await?;
    for input in change
        .add_blocker
        .iter_mut()
        .chain(&mut change.remove_blocker)
    {
        if let Some((kind, number)) = NamedBlocker::parse(input)?.numbered() {
            *input = ItemRef::numbered(&repository, kind, number)?.to_string();
        }
    }
    Ok(serde_json::to_value(Operation::Space(
        SpaceMethod::SetSpace {
            space: target.clone(),
            change,
        },
    ))?)
}
