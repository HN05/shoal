use anyhow::Result;
use rusqlite::Connection;
use shoal_ids::space_ids::SpaceId;

pub(super) fn link_spaces(db: &Connection) -> Result<()> {
    let kept = crate::state::load::kept(db)?;
    let links = kept.records.get("space_parents");
    let Some(spaces) = kept.records.get("spaces") else {
        return Ok(());
    };
    for key in spaces.keys() {
        if key.as_str() == SpaceId::ROOT || links.is_some_and(|links| links.contains_key(key)) {
            continue;
        }
        let space = SpaceId::from(key.as_str().to_owned());
        let link = serde_json::json!({"space_id": space, "parent_id": SpaceId::ROOT});
        crate::kinds::put_moved(db, "space_parents", key, Some(&space), &link)?;
    }
    Ok(())
}
