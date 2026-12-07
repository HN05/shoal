//! The Rust of the migration that moves what spaces link into the store's
//! records: their PR registrations and titles, their assigned issues, the
//! assignments Shoal made, their opened and related items, what their
//! watches and polls saw of each, and their lookups of merges' runs. It builds
//! each record as JSON in the shape the kinds had at that migration, which
//! later changes to the kinds' types leave alone.
use anyhow::{Result, bail};
use rusqlite::{Connection, Row};
use serde_json::{Map, Value};
use shoal_ids::space_ids::SpaceId;
use shoal_store::{Key, kinds::put_moved};

/// Append a record for each row of the tables that move, before they go.
pub(super) fn move_into_records(db: &Connection) -> Result<()> {
    move_registrations(db)?;
    move_titles(db)?;
    move_issues(db)?;
    move_assignments(db)?;
    move_agent_issues(db)?;
    move_items(db)?;
    move_seen(db, "pr_activity")?;
    move_seen(db, "space_item_activity")?;
    move_pending(db)?;
    move_lookups(db)
}

/// Each space's PR registration, with its space.
fn move_registrations(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT space_id,record FROM pr_cleanup")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let space: String = row.get(0)?;
        let mut registration = object(row, 1)?;
        registration.insert("space_id".into(), Value::from(space.as_str()));
        let space = SpaceId::from(space);
        put_moved(
            db,
            "pr_cleanup",
            &Key::new(space.as_str()),
            Some(&space),
            &registration,
        )?;
    }
    Ok(())
}

/// Each assigned PR's title, with its space and URL.
fn move_titles(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT space_id,url,record FROM space_pr_titles")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (space, url): (String, String) = (row.get(0)?, row.get(1)?);
        let mut title = object(row, 2)?;
        title.insert("space_id".into(), Value::from(space.as_str()));
        title.insert("url".into(), Value::from(url.as_str()));
        let key = Key::of(&[&space, &url]);
        put_moved(db, "space_pr_titles", &key, Some(&space.into()), &title)?;
    }
    Ok(())
}

/// Each issue a space links as assigned, with its details where it has
/// them, at its row's place in the order of the links.
fn move_issues(db: &Connection) -> Result<()> {
    let mut statement = db.prepare(
        "SELECT i.space_id,i.url,i.rowid,d.record FROM space_issue i
         LEFT JOIN space_issue_details d USING(space_id,url)",
    )?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (space, url): (String, String) = (row.get(0)?, row.get(1)?);
        let mut issue = match row.get::<_, Option<String>>(3)? {
            Some(_) => object(row, 3)?,
            None => ["title", "error", "assignee", "linked_by"]
                .into_iter()
                .map(|field| (field.to_owned(), Value::Null))
                .collect(),
        };
        issue.insert("space_id".into(), Value::from(space.as_str()));
        issue.insert("url".into(), Value::from(url.as_str()));
        issue.insert("position".into(), Value::from(row.get::<_, i64>(2)?));
        let key = Key::of(&[&space, &url]);
        put_moved(db, "space_issue", &key, Some(&space.into()), &issue)?;
    }
    Ok(())
}

/// Each of the user's logins Shoal added to an issue.
fn move_assignments(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT url,login FROM issue_assignments")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (url, login): (String, String) = (row.get(0)?, row.get(1)?);
        let key = Key::of(&[&url, &login.to_ascii_lowercase()]);
        let assignment = Map::from_iter([
            ("url".to_owned(), Value::from(url)),
            ("login".to_owned(), Value::from(login)),
        ]);
        put_moved(db, "issue_assignments", &key, None, &assignment)?;
    }
    Ok(())
}

/// Each issue this Shoal put the agent account on.
fn move_agent_issues(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT url FROM agent_assigned_issues")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let url: String = row.get(0)?;
        let issue = Map::from_iter([("url".to_owned(), Value::from(url.as_str()))]);
        put_moved(db, "agent_assigned_issues", &Key::new(url), None, &issue)?;
    }
    Ok(())
}

/// Each item a space records as opened or related, with its details, at
/// its row's place in the order of the space's items.
fn move_items(db: &Connection) -> Result<()> {
    let mut statement = db.prepare(
        "SELECT i.space_id,i.relation,i.kind,i.url,i.rowid,d.record FROM space_items i
         JOIN space_item_details d USING(space_id,relation,url)",
    )?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let space: String = row.get(0)?;
        let (relation, url): (String, String) = (row.get(1)?, row.get(3)?);
        let mut item = object(row, 5)?;
        item.insert("space_id".into(), Value::from(space.as_str()));
        item.insert("relation".into(), Value::from(relation.as_str()));
        item.insert("kind".into(), Value::from(row.get::<_, String>(2)?));
        item.insert("url".into(), Value::from(url.as_str()));
        item.insert("position".into(), Value::from(row.get::<_, i64>(4)?));
        let key = Key::of(&[&space, &relation, &url]);
        put_moved(db, "space_items", &key, Some(&space.into()), &item)?;
    }
    Ok(())
}

/// What each space's watch cursor, or its background poll, in `table`, saw
/// of an item, with the state its row kept apart.
fn move_seen(db: &Connection, table: &str) -> Result<()> {
    let mut statement = db.prepare(&format!("SELECT space_id,url,state,record FROM {table}"))?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (space, url): (String, String) = (row.get(0)?, row.get(1)?);
        let mut seen = object(row, 3)?;
        seen.insert("space_id".into(), Value::from(space.as_str()));
        seen.insert("url".into(), Value::from(url.as_str()));
        if let Some(state) = row.get::<_, Option<String>>(2)? {
            seen.insert("state".into(), Value::from(state));
        }
        let key = Key::of(&[&space, &url]);
        put_moved(db, table, &key, Some(&space.into()), &seen)?;
    }
    Ok(())
}

/// The updates each space's watch delivered from an item that wait for
/// their acknowledgement.
fn move_pending(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT space_id,url,updates FROM pending_updates")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (space, url): (String, String) = (row.get(0)?, row.get(1)?);
        let updates: Value = serde_json::from_str(&row.get::<_, String>(2)?)?;
        let pending = Map::from_iter([
            ("space_id".to_owned(), Value::from(space.as_str())),
            ("url".to_owned(), Value::from(url.as_str())),
            ("updates".to_owned(), updates),
        ]);
        let key = Key::of(&[&space, &url]);
        put_moved(db, "pending_updates", &key, Some(&space.into()), &pending)?;
    }
    Ok(())
}

/// Each space's lookup of a merge's runs, with what it follows the merge of
/// and where it stands.
fn move_lookups(db: &Connection) -> Result<()> {
    let mut statement = db.prepare(
        "SELECT space_id,pr_url,remote_url,merge_commit,looking,ended,record FROM merge_runs",
    )?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (space, commit): (String, String) = (row.get(0)?, row.get(3)?);
        let merged = match (
            row.get::<_, Option<String>>(1)?,
            row.get::<_, Option<String>>(2)?,
        ) {
            (Some(pr), None) => Map::from_iter([("pr".to_owned(), Value::from(pr))]),
            (None, Some(remote)) => Map::from_iter([("push".to_owned(), Value::from(remote))]),
            _ => bail!("a merge lookup that names both or neither of a PR and a remote"),
        };
        let state = match (row.get::<_, bool>(4)?, row.get::<_, bool>(5)?) {
            (_, true) => "ended",
            (true, false) => "looking",
            (false, false) => "following",
        };
        let mut lookup = object(row, 6)?;
        lookup.insert("space_id".into(), Value::from(space.as_str()));
        lookup.insert("merged".into(), Value::Object(merged));
        lookup.insert("merge_commit".into(), Value::from(commit.as_str()));
        lookup.insert("state".into(), Value::from(state));
        let key = Key::of(&[&space, &commit]);
        put_moved(db, "merge_runs", &key, Some(&space.into()), &lookup)?;
    }
    Ok(())
}

/// The JSON object column `at` of `row` holds.
fn object(row: &Row<'_>, at: usize) -> Result<Map<String, Value>> {
    let value: Value = serde_json::from_str(&row.get::<_, String>(at)?)?;
    let Value::Object(object) = value else {
        bail!("a record that is no JSON object");
    };
    Ok(object)
}
