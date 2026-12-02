//! What a space keeps of each issue it links as assigned beside the link
//! itself, which core's `space_issue` holds for the other subsystems: the
//! issue's title, who assigned it and the user's login it stands for.
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_forge_types::items::reference::ItemRef;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::Actor;
use shoal_store::Write;
use shoal_store::records::Json;

shoal_store::stored_record! {
    /// An assigned issue's details, beside its space and its URL.
    DetailsRecord(Details) in space_issue_details.record;
    schema = crate::SCHEMA;
    samples = tests::details();
}

/// An assigned issue's details. A link the space recorded another way,
/// such as a store seed's, has none of them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Details {
    pub title: Option<String>,
    pub error: Option<String>,
    /// The user's login the space stands for among the issue's assignees.
    pub assignee: Option<String>,
    /// Who assigned it, while the space's agent works it.
    pub linked_by: Option<Actor>,
}

impl Details {
    /// The details of an issue `assigner` newly assigns, with `title` where
    /// the caller knows it.
    pub fn assigned(title: Option<String>, assigner: Actor) -> Self {
        Self {
            title,
            linked_by: Some(assigner),
            ..Self::default()
        }
    }

    /// These details once `assigner` assigns the issue again, with `title`
    /// where the caller knows it: an agent's assignment stays the agent's.
    pub fn reassigned(self, title: Option<String>, assigner: Actor) -> Self {
        Self {
            title: title.or(self.title),
            linked_by: match assigner {
                Actor::Agent => Some(Actor::Agent),
                Actor::User => self.linked_by,
            },
            ..self
        }
    }
}

/// An issue a space links as assigned, with its details.
pub struct Linked<K> {
    /// The space, or the issue, it is linked by.
    pub key: K,
    pub details: Details,
}

/// The details in `row`'s `record`, none for a link without them.
fn details(row: &rusqlite::Row<'_>, index: usize) -> rusqlite::Result<Details> {
    let record = row.get::<_, Option<Json<DetailsRecord>>>(index)?;
    Ok(record.map(Json::into_inner).unwrap_or_default())
}

/// The issues the space `id` links as assigned, in the order it linked
/// them.
pub fn of_space(db: &Connection, id: &SpaceId) -> rusqlite::Result<Vec<Linked<ItemRef>>> {
    db.prepare_cached(
        "SELECT i.url,d.record FROM space_issue i
         LEFT JOIN space_issue_details d USING(space_id,url)
         WHERE i.space_id=?1 ORDER BY i.rowid",
    )?
    .query_map([id], |row| {
        Ok(Linked {
            key: row.get(0)?,
            details: details(row, 1)?,
        })
    })?
    .collect()
}

/// The spaces that link the issue `url` as assigned.
pub fn of_issue(db: &Connection, url: &str) -> Result<Vec<Linked<SpaceId>>> {
    Ok(db
        .prepare_cached(
            "SELECT i.space_id,d.record FROM space_issue i
             LEFT JOIN space_issue_details d USING(space_id,url)
             WHERE i.url=?1 ORDER BY i.rowid",
        )?
        .query_map([url], |row| {
            Ok(Linked {
                key: row.get(0)?,
                details: details(row, 1)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

/// The details of the issue `url` the space `id` links as assigned, none
/// when it does not link it.
pub fn get(db: &Connection, id: &SpaceId, url: &str) -> Result<Option<Details>> {
    Ok(db
        .query_row(
            "SELECT d.record FROM space_issue i
             LEFT JOIN space_issue_details d USING(space_id,url)
             WHERE i.space_id=?1 AND i.url=?2",
            params![id, url],
            |row| details(row, 0),
        )
        .optional()?)
}

/// Link the issue `url` to the space `id` as assigned, returning whether
/// it is a new link.
pub fn link(db: &Write<'_>, id: &SpaceId, url: &str) -> Result<bool> {
    let added = db.execute(
        "INSERT INTO space_issue(space_id,url) VALUES (?1,?2) ON CONFLICT DO NOTHING",
        params![id, url],
    )?;
    Ok(added == 1)
}

/// Keep `details` for the issue `url` the space `id` links.
pub fn keep(db: &Write<'_>, id: &SpaceId, url: &str, details: Details) -> Result<()> {
    db.execute(
        "INSERT INTO space_issue_details(space_id,url,record) VALUES (?1,?2,?3)
         ON CONFLICT(space_id,url) DO UPDATE SET record=excluded.record",
        params![id, url, Json::<DetailsRecord>::new(details)],
    )?;
    Ok(())
}

/// Change with `change` the details of the issue `url` the space `id`
/// links, returning whether it links the issue.
pub fn amend(
    db: &Write<'_>,
    id: &SpaceId,
    url: &str,
    change: impl FnOnce(&mut Details),
) -> Result<bool> {
    let Some(mut details) = get(db, id, url)? else {
        return Ok(false);
    };
    change(&mut details);
    keep(db, id, url, details)?;
    Ok(true)
}

/// Unlink the issue `url` from the space `id`, with its details.
pub fn unlink(db: &Write<'_>, id: &SpaceId, url: &str) -> Result<()> {
    db.execute(
        "DELETE FROM space_issue WHERE space_id=?1 AND url=?2",
        params![id, url],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests;
