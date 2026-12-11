//! The Rust of the migrations that move the daemon base's tables into the
//! store's records. Each builds its records as JSON in the shape the kinds
//! had at that migration, which later changes to the kinds' types leave
//! alone.
use anyhow::{Context, Result, bail};
use rusqlite::{Connection, OptionalExtension as _, Row};
use serde_json::{Map, Value};
use shoal_ids::space_ids::SpaceId;
use shoal_store::{Key, kinds::put_moved};

/// Append a record for each host whose forge the daemon recorded, before
/// the table goes.
pub(super) fn move_forge_hosts(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT host,record FROM forge_hosts")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let host: String = row.get(0)?;
        let mut record = object(row, 1)?;
        record.insert("host".into(), Value::from(host.as_str()));
        put_moved(db, "forge_hosts", &Key::new(host), None, &record)?;
    }
    Ok(())
}

/// Append a record for each space an agent started in, before the table
/// goes.
pub(super) fn move_started_spaces(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT space_id FROM started_spaces")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let space: String = row.get(0)?;
        let record = Map::from_iter([("space_id".to_owned(), Value::from(space.as_str()))]);
        let id = SpaceId::from(space);
        put_moved(
            db,
            "started_spaces",
            &Key::new(id.as_str()),
            Some(&id),
            &record,
        )?;
    }
    Ok(())
}

/// The repository, kind and key a record of runs keeps the runs of.
type RunsOf = (String, String, String);

/// Append a record for each key's runs, the latest first, before the
/// table goes.
pub(super) fn move_run_usage(db: &Connection) -> Result<()> {
    let mut statement = db.prepare(
        "SELECT repository_id,kind,key,family,ended_at,whole,oom_killed,record FROM run_usage
            ORDER BY repository_id,kind,key,ended_at DESC,rowid DESC",
    )?;
    let mut rows = statement.query([])?;
    let mut keys: Vec<(RunsOf, Map<String, Value>)> = Vec::new();
    while let Some(row) = rows.next()? {
        let id: RunsOf = (row.get(0)?, row.get(1)?, row.get(2)?);
        if keys.last().is_none_or(|(last, _)| *last != id) {
            let mut runs = Map::new();
            runs.insert("repository_id".into(), Value::from(id.0.as_str()));
            runs.insert("kind".into(), Value::from(id.1.as_str()));
            runs.insert("key".into(), serde_json::from_str(&id.2)?);
            if let Some(family) = row.get::<_, Option<String>>(3)? {
                runs.insert("family".into(), serde_json::from_str(&family)?);
            }
            runs.insert("runs".into(), Value::Array(Vec::new()));
            keys.push((id, runs));
        }
        let mut run = object(row, 7)?;
        run.insert("ended_at".into(), Value::from(row.get::<_, i64>(4)?));
        run.insert("whole".into(), Value::from(row.get::<_, bool>(5)?));
        run.insert("oom_killed".into(), Value::from(row.get::<_, bool>(6)?));
        let (_, runs) = keys.last_mut().expect("a key was pushed");
        if let Some(Value::Array(kept)) = runs.get_mut("runs") {
            kept.push(Value::Object(run));
        }
    }
    for ((repository, kind, key), runs) in keys {
        let id = Key::of(&[&repository, &kind, &key]);
        put_moved(db, "run_usage", &id, None, &runs)?;
    }
    Ok(())
}

/// Append a record for each alert, with its attachments, each delivery
/// one stands for, the alerts' sequence and what this machine keeps of a
/// hub's numbers, before their tables go.
pub(super) fn move_alerts(db: &Connection) -> Result<()> {
    let last = move_alert_rows(db)?;
    move_alert_sequence(db, last)?;
    move_deliveries(db)?;
    move_hub_numbering(db)
}

/// Each alert, its columns and the paths it attaches in its record; one a
/// release recorded without a place takes one after the last. Returns the
/// last place an alert took.
fn move_alert_rows(db: &Connection) -> Result<i64> {
    let sequence: String =
        db.query_row("SELECT record FROM alert_sequence", [], |row| row.get(0))?;
    let mut last = serde_json::from_str::<Value>(&sequence)?["last"]
        .as_i64()
        .unwrap_or(0);
    let mut statement = db.prepare(
        "SELECT id,seq,created_at,sender,recipient_id,space_id,wakes,for_user,read,in_chat,record
            FROM alerts ORDER BY seq IS NULL, seq, id",
    )?;
    let mut attached =
        db.prepare("SELECT path FROM alert_attachments WHERE alert_id=?1 ORDER BY position")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let id: i64 = row.get(0)?;
        let seq = match row.get::<_, Option<i64>>(1)? {
            Some(seq) => seq,
            None => last + 1,
        };
        last = last.max(seq);
        let mut alert = object(row, 10)?;
        alert.retain(|_, value| !value.is_null());
        let recipient: String = row.get(4)?;
        let columns = [
            ("id", Value::from(id)),
            ("seq", Value::from(seq)),
            ("created_at", Value::from(row.get::<_, i64>(2)?)),
            ("sender", Value::from(row.get::<_, String>(3)?)),
            ("recipient_id", Value::from(recipient.as_str())),
            ("wakes", Value::from(row.get::<_, bool>(6)?)),
            ("for_user", Value::from(row.get::<_, bool>(7)?)),
            ("read", Value::from(row.get::<_, bool>(8)?)),
        ];
        alert.extend(columns.map(|(name, value)| (name.to_owned(), value)));
        if let Some(space) = row.get::<_, Option<String>>(5)? {
            alert.insert("space_id".into(), Value::from(space));
        }
        if row.get::<_, bool>(9)? {
            alert.insert("in_chat".into(), Value::from(true));
        }
        let paths = attached.query_map([id], |row| row.get::<_, String>(0))?;
        let paths: Vec<Value> = paths
            .map(|path| path.map(Value::from))
            .collect::<rusqlite::Result<_>>()?;
        if !paths.is_empty() {
            alert.insert("attachments".into(), Value::Array(paths));
        }
        let space = SpaceId::from(recipient).unless_root();
        put_moved(
            db,
            "alerts",
            &Key::new(id.to_string()),
            space.as_ref(),
            &alert,
        )?;
    }
    Ok(last)
}

/// The last place an alert took, and the highest number the store gave
/// one, which SQLite's sequence of the table kept.
fn move_alert_sequence(db: &Connection, last: i64) -> Result<()> {
    let highest: i64 = db.query_row(
        "SELECT MAX(COALESCE((SELECT seq FROM sqlite_sequence WHERE name='alerts'), 0),
            COALESCE((SELECT MAX(id) FROM alerts), 0))",
        [],
        |row| row.get(0),
    )?;
    if last == 0 && highest == 0 {
        return Ok(());
    }
    let sequence = Map::from_iter([
        ("last".to_owned(), Value::from(last)),
        ("highest".to_owned(), Value::from(highest)),
    ]);
    put_moved(db, "alert_sequence", &Key::new("last"), None, &sequence)
}

/// Each delivery an alert stands for.
fn move_deliveries(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT delivery,alert_id FROM alert_deliveries")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (delivery, alert): (String, i64) = (row.get(0)?, row.get(1)?);
        let delivered = Map::from_iter([
            ("delivery".to_owned(), Value::from(delivery.as_str())),
            ("alert_id".to_owned(), Value::from(alert)),
        ]);
        put_moved(
            db,
            "alert_deliveries",
            &Key::new(delivery),
            None,
            &delivered,
        )?;
    }
    Ok(())
}

/// What this machine keeps of a hub's numbers, its spares in its record,
/// and each number that waits for the hub to confirm it.
fn move_hub_numbering(db: &Connection) -> Result<()> {
    let numbering: Option<String> = db
        .query_row("SELECT record FROM hub_alert_numbering", [], |row| {
            row.get(0)
        })
        .optional()?;
    if let Some(numbering) = numbering {
        let mut numbering = match serde_json::from_str(&numbering)? {
            Value::Object(object) => object,
            other => bail!("a hub's numbering holds {other}, not an object"),
        };
        let mut statement =
            db.prepare("SELECT number FROM hub_alert_numbering_spares ORDER BY number")?;
        let spares = statement.query_map([], |row| row.get::<_, i64>(0))?;
        let spares: Vec<Value> = spares
            .map(|spare| spare.map(Value::from))
            .collect::<rusqlite::Result<_>>()?;
        numbering.insert("spares".into(), Value::Array(spares));
        put_moved(
            db,
            "hub_alert_numbering",
            &Key::new("hub"),
            None,
            &numbering,
        )?;
    }
    let mut statement = db.prepare("SELECT number FROM hub_unconfirmed_alerts")?;
    let numbers = statement.query_map([], |row| row.get::<_, i64>(0))?;
    for number in numbers {
        let number = number?;
        let unconfirmed = Map::from_iter([("number".to_owned(), Value::from(number))]);
        put_moved(
            db,
            "hub_unconfirmed_alerts",
            &Key::new(number.to_string()),
            None,
            &unconfirmed,
        )?;
    }
    Ok(())
}

/// Append a record for each claim, with its mode and subjects, and go on
/// with the IDs the claims table gave, before the tables of the claims'
/// state and subjects go.
pub(super) fn move_claims(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT id,mode,record FROM claim_states ORDER BY id")?;
    let mut subjects =
        db.prepare("SELECT subject FROM claim_subjects WHERE claim=?1 ORDER BY subject")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let id: i64 = row.get(0)?;
        let mut claim = object(row, 2)?;
        let held = subjects.query_map([id], |row| row.get::<_, String>(0))?;
        let held: Vec<Value> = held
            .map(|subject| subject.map(Value::from))
            .collect::<rusqlite::Result<_>>()?;
        claim.insert("id".into(), Value::from(id));
        claim.insert("mode".into(), Value::from(row.get::<_, String>(1)?));
        claim.insert("subjects".into(), Value::Array(held));
        put_moved(db, "claims", &Key::new(id.to_string()), None, &claim)?;
    }
    let last: i64 = db.query_row(
        "SELECT MAX(COALESCE((SELECT seq FROM sqlite_sequence WHERE name='claims'), 0),
            COALESCE((SELECT MAX(id) FROM claims), 0))",
        [],
        |row| row.get(0),
    )?;
    match last {
        0 => Ok(()),
        last => shoal_store::kind_ids::moved(db, "claims", last),
    }
}

/// The JSON object that column `at` of `row` holds.
fn object(row: &Row<'_>, at: usize) -> Result<Map<String, Value>> {
    let text: String = row.get(at)?;
    match serde_json::from_str(&text)? {
        Value::Object(object) => Ok(object),
        other => Err(anyhow::anyhow!("a record holds {other}, not an object"))
            .context("read a stored record"),
    }
}
