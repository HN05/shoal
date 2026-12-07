//! The Rust of the migrations that move the hub's tables into the store's
//! records. Each builds its records as JSON in the shape the kinds had at
//! that migration, which later changes to the kinds' types leave alone.
use anyhow::{Result, bail};
use rusqlite::{Connection, OptionalExtension as _, Row};
use serde_json::{Map, Value};
use shoal_ids::space_ids::SpaceId;
use shoal_store::{Key, kinds::put_moved};

/// Append a record for each escalated thread, taken nonce, known tree and
/// kept CI job, before their tables go.
pub(super) fn move_leaves(db: &Connection) -> Result<()> {
    move_escalations(db)?;
    move_nonces(db)?;
    move_known_tree(db)?;
    move_job_reruns(db)
}

fn move_escalations(db: &Connection) -> Result<()> {
    let mut statement =
        db.prepare("SELECT space_id,number,created_at FROM hub_escalated_threads")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (space, number, created_at): (String, i64, i64) =
            (row.get(0)?, row.get(1)?, row.get(2)?);
        let key = Key::of(&[&space, &number.to_string(), &created_at.to_string()]);
        let record = serde_json::json!({
            "space_id": space, "number": number, "created_at": created_at,
        });
        let space = SpaceId::from(space);
        put_moved(db, "hub_escalated_threads", &key, Some(&space), &record)?;
    }
    Ok(())
}

fn move_nonces(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT nonce,expires_at FROM hub_forward_nonces")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (nonce, expires_at): (String, i64) = (row.get(0)?, row.get(1)?);
        let record = serde_json::json!({ "nonce": nonce, "expires_at": expires_at });
        put_moved(db, "hub_forward_nonces", &Key::new(nonce), None, &record)?;
    }
    Ok(())
}

fn move_known_tree(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT tree FROM hub_known_tree")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let tree = Value::Object(object(row, 0)?);
        put_moved(db, "hub_known_tree", &Key::new("tree"), None, &tree)?;
    }
    Ok(())
}

fn move_job_reruns(db: &Connection) -> Result<()> {
    let mut statement =
        db.prepare("SELECT run_url,job_id,member_id,record FROM hub_ci_job_reruns")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (run, job, member): (String, i64, String) = (row.get(0)?, row.get(1)?, row.get(2)?);
        let mut record = object(row, 3)?;
        let key = Key::of(&[&run, &job.to_string()]);
        record.insert("run".into(), Value::from(run));
        record.insert("job".into(), Value::from(job));
        record.insert("member_id".into(), Value::from(member));
        put_moved(db, "hub_ci_job_reruns", &key, None, &record)?;
    }
    Ok(())
}

/// Append a record for each overlapping pair and each of its deliveries,
/// before their tables go.
pub(super) fn move_overlaps(db: &Connection) -> Result<()> {
    let mut statement =
        db.prepare("SELECT url,first_id,second_id,told,record FROM hub_issue_overlaps")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (url, first, second): (String, String, String) =
            (row.get(0)?, row.get(1)?, row.get(2)?);
        let mut record = object(row, 4)?;
        let key = Key::of(&[&url, &first, &second]);
        record.insert("url".into(), Value::from(url));
        record.insert("first_id".into(), Value::from(first));
        record.insert("second_id".into(), Value::from(second));
        if row.get::<_, bool>(3)? {
            record.insert("told".into(), Value::from(true));
        }
        put_moved(db, "hub_issue_overlaps", &key, None, &record)?;
    }
    let mut statement =
        db.prepare("SELECT url,first_id,second_id,recipient FROM hub_issue_overlap_deliveries")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let parts: [String; 4] = [row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?];
        let key = Key::of(&parts.each_ref().map(String::as_str));
        let [url, first_id, second_id, recipient] = parts;
        let record = serde_json::json!({
            "url": url, "first_id": first_id, "second_id": second_id, "recipient": recipient,
        });
        put_moved(db, "hub_issue_overlap_deliveries", &key, None, &record)?;
    }
    Ok(())
}

/// Append a record for each of the hub's copies of the shared items and of
/// the copies a machine agreed on, before their tables go.
pub(super) fn move_shared_items(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT kind,key,value,revision FROM hub_shared_items")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (kind, key): (String, String) = (row.get(0)?, row.get(1)?);
        let record = serde_json::json!({
            "kind": kind, "key": key, "value": value(row, 2)?, "revision": row.get::<_, i64>(3)?,
        });
        put_moved(
            db,
            "hub_shared_items",
            &Key::of(&[&kind, &key]),
            None,
            &record,
        )?;
    }
    let mut statement = db.prepare("SELECT kind,key,value,record FROM shared_items")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (kind, key): (String, String) = (row.get(0)?, row.get(1)?);
        let mut record = object(row, 3)?;
        let item_key = Key::of(&[&kind, &key]);
        record.insert("value".into(), value(row, 2)?);
        record.insert("kind".into(), Value::from(kind));
        record.insert("key".into(), Value::from(key));
        put_moved(db, "shared_items", &item_key, None, &record)?;
    }
    Ok(())
}

/// Append a record for each alert number the hub keeps or holds back and
/// each copy of a machine's alert, before their tables go.
pub(super) fn move_alerts(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT number,member_id,spare FROM hub_alert_numbers")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let number: i64 = row.get(0)?;
        let mut record =
            serde_json::json!({ "number": number, "member_id": row.get::<_, String>(1)? });
        if row.get::<_, bool>(2)? {
            record["spare"] = Value::from(true);
        }
        put_moved(
            db,
            "hub_alert_numbers",
            &Key::new(number.to_string()),
            None,
            &record,
        )?;
    }
    let mut statement = db.prepare("SELECT number,freed_at FROM hub_freed_alert_numbers")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (number, freed_at): (i64, i64) = (row.get(0)?, row.get(1)?);
        let record = serde_json::json!({ "number": number, "freed_at": freed_at });
        put_moved(
            db,
            "hub_freed_alert_numbers",
            &Key::new(number.to_string()),
            None,
            &record,
        )?;
    }
    let mut statement =
        db.prepare("SELECT member_id,id,alert,read_marked,deleted,record FROM hub_user_alerts")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (member, id): (String, i64) = (row.get(0)?, row.get(1)?);
        let mut record = object(row, 5)?;
        let key = Key::of(&[&member, &id.to_string()]);
        record.insert("member_id".into(), Value::from(member));
        record.insert("id".into(), Value::from(id));
        record.insert("alert".into(), value(row, 2)?);
        for (at, flag) in [(3, "read_marked"), (4, "deleted")] {
            if row.get::<_, bool>(at)? {
                record.insert(flag.into(), Value::from(true));
            }
        }
        put_moved(db, "hub_user_alerts", &key, None, &record)?;
    }
    Ok(())
}

/// Append a record for each call the outbox keeps, before its table goes.
pub(super) fn move_outbox(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT seq,call FROM hub_outbox")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let seq: i64 = row.get(0)?;
        let record = serde_json::json!({ "seq": seq, "call": value(row, 1)? });
        put_moved(
            db,
            "hub_outbox",
            &Key::new(format!("{seq:020}")),
            None,
            &record,
        )?;
    }
    Ok(())
}

/// Append a record of whether this machine numbers its spaces from the
/// hub's sequence, of each spare and spent number and of each number kept
/// for an import, before their tables go.
pub(super) fn move_numbering(db: &Connection) -> Result<()> {
    if shoal_store::exists(db, "SELECT 1 FROM hub_numbering", [])? {
        put_moved(
            db,
            "hub_numbering",
            &Key::new("numbering"),
            None,
            &serde_json::json!({}),
        )?;
    }
    for table in ["hub_numbering_spares", "hub_numbering_spent"] {
        let mut statement = db.prepare(&format!("SELECT number FROM {table}"))?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            let number: i64 = row.get(0)?;
            let record = serde_json::json!({ "number": number });
            put_moved(db, table, &Key::new(number.to_string()), None, &record)?;
        }
    }
    let mut statement = db.prepare("SELECT space_id,record FROM hub_kept_numbers")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let space: String = row.get(0)?;
        let mut record = object(row, 1)?;
        record.insert("space_id".into(), Value::from(space.as_str()));
        let key = Key::new(space.as_str());
        put_moved(
            db,
            "hub_kept_numbers",
            &key,
            Some(&SpaceId::from(space)),
            &record,
        )?;
    }
    Ok(())
}

/// Append a record of the hub's key pair and of this machine's membership,
/// before their tables go.
pub(super) fn move_identities(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT record FROM hub_identity")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let record = Value::Object(object(row, 0)?);
        put_moved(db, "hub_identity", &Key::new("hub_key"), None, &record)?;
    }
    let mut statement = db.prepare("SELECT url,connect,revoked,record FROM hub_membership")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let mut record = object(row, 3)?;
        if let Some(url) = row.get::<_, Option<String>>(0)? {
            record.insert("url".into(), Value::from(url));
        }
        let connect = value(row, 1)?;
        if !connect.is_null() {
            record.insert("connect".into(), connect);
        }
        if row.get::<_, bool>(2)? {
            record.insert("revoked".into(), Value::from(true));
        }
        put_moved(db, "hub_membership", &Key::new("membership"), None, &record)?;
    }
    Ok(())
}

/// Append a record for what each dark machine lagged, had busy and had
/// tried, and for each call the hub holds, before their tables go.
pub(super) fn move_dark_and_queue(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT space_id,member_id,record FROM hub_dark_lags")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (space, member): (String, String) = (row.get(0)?, row.get(1)?);
        let mut record = object(row, 2)?;
        let key = Key::new(space.as_str());
        record.insert("space_id".into(), Value::from(space));
        record.insert("member_id".into(), Value::from(member));
        put_moved(db, "hub_dark_lags", &key, None, &record)?;
    }
    for table in ["hub_dark_busy", "hub_dark_tried"] {
        let mut statement = db.prepare(&format!("SELECT space_id,member_id FROM {table}"))?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            let (space, member): (String, String) = (row.get(0)?, row.get(1)?);
            let key = match table {
                "hub_dark_busy" => Key::new(space.as_str()),
                _ => Key::of(&[&member, &space]),
            };
            let record = serde_json::json!({ "space_id": space, "member_id": member });
            put_moved(db, table, &key, None, &record)?;
        }
    }
    let mut statement =
        db.prepare("SELECT seq,member_id,call,record,expires_at,delivering FROM hub_queue")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let seq: i64 = row.get(0)?;
        let mut record = object(row, 3)?;
        record.insert("seq".into(), Value::from(seq));
        record.insert("member_id".into(), Value::from(row.get::<_, String>(1)?));
        record.insert("call".into(), value(row, 2)?);
        record.insert("expires_at".into(), Value::from(row.get::<_, i64>(4)?));
        if row.get::<_, bool>(5)? {
            record.insert("delivering".into(), Value::from(true));
        }
        put_moved(
            db,
            "hub_queue",
            &Key::new(format!("{seq:020}")),
            None,
            &record,
        )?;
    }
    Ok(())
}

/// Append a record for each span a machine was there and each setting a
/// machine fetched from another's command, before their tables go.
pub(super) fn move_presence_and_fetches(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT member_id,started_at,ended_at FROM hub_presence")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (member, started_at, ended_at): (String, i64, i64) =
            (row.get(0)?, row.get(1)?, row.get(2)?);
        let key = Key::of(&[&member, &started_at.to_string()]);
        let record = serde_json::json!({
            "member_id": member, "started_at": started_at, "ended_at": ended_at,
        });
        put_moved(db, "hub_presence", &key, None, &record)?;
    }
    let mut statement =
        db.prepare("SELECT requester,machine,setting,record FROM hub_value_fetches")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let parts: [String; 3] = [row.get(0)?, row.get(1)?, row.get(2)?];
        let key = Key::of(&parts.each_ref().map(String::as_str));
        let [requester, machine, setting] = parts;
        let mut record = object(row, 3)?;
        record.insert("requester".into(), Value::from(requester));
        record.insert("machine".into(), Value::from(machine));
        record.insert("setting".into(), Value::from(setting));
        put_moved(db, "hub_value_fetches", &key, None, &record)?;
    }
    Ok(())
}

/// Append a record for each machine's claim of a space ID and of the last
/// revision the hub took, before their tables go.
pub(super) fn move_space_claims(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT space_id,member_id,record FROM hub_space_claims")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (space, member): (String, String) = (row.get(0)?, row.get(1)?);
        let mut record = object(row, 2)?;
        let key = Key::new(space.as_str());
        record.insert("space_id".into(), Value::from(space.as_str()));
        record.insert("member_id".into(), Value::from(member));
        put_moved(
            db,
            "hub_space_claims",
            &key,
            Some(&SpaceId::from(space)),
            &record,
        )?;
    }
    let last: Option<i64> = db
        .query_row(
            "SELECT seq FROM sqlite_sequence WHERE name='hub_revisions'",
            [],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(revision) = last {
        let record = serde_json::json!({ "revision": revision });
        put_moved(db, "hub_revisions", &Key::new("latest"), None, &record)?;
    }
    Ok(())
}

/// Append a record for each operation of the hub's operations tables, with
/// the last ID each table gave, before the tables go.
pub(super) fn move_operations(db: &Connection) -> Result<()> {
    for table in [
        "hub_member_operations",
        "hub_directory_operations",
        "hub_machine_operations",
    ] {
        let mut statement = db.prepare(&format!(
            "SELECT id,subject,kind,state,claim,record,created_at FROM {table}"
        ))?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            let id: i64 = row.get(0)?;
            let mut operation = serde_json::json!({
                "id": id,
                "subject": row.get::<_, String>(1)?,
                "kind": row.get::<_, String>(2)?,
                "state": row.get::<_, String>(3)?,
                "record": value(row, 5)?,
                "created_at": row.get::<_, i64>(6)?,
            });
            if let Some(claim) = row.get::<_, Option<i64>>(4)? {
                operation["claim"] = Value::from(claim);
            }
            put_moved(db, table, &Key::new(format!("{id:020}")), None, &operation)?;
        }
        let last: Option<i64> = db
            .query_row(
                "SELECT seq FROM sqlite_sequence WHERE name=?1",
                [table],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(last) = last {
            shoal_store::kind_ids::moved(db, table, last)?;
        }
    }
    Ok(())
}

/// Append a record for each listed space, copy, removed space a machine
/// keeps, number the hub keeps and number a machine reserves, before their
/// tables go.
pub(super) fn move_directory(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT space_id,member_id,summary,record FROM hub_spaces")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (space, member): (String, String) = (row.get(0)?, row.get(1)?);
        let mut record = object(row, 3)?;
        record.insert("space_id".into(), Value::from(space.as_str()));
        record.insert("member_id".into(), Value::from(member));
        record.insert("summary".into(), value(row, 2)?);
        let key = Key::new(space.as_str());
        put_moved(db, "hub_spaces", &key, Some(&SpaceId::from(space)), &record)?;
    }
    let mut statement =
        db.prepare("SELECT space_id,member_id,summary,handed_over,record FROM hub_space_copies")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (space, member): (String, String) = (row.get(0)?, row.get(1)?);
        let mut record = object(row, 4)?;
        let key = Key::of(&[&space, &member]);
        record.insert("space_id".into(), Value::from(space.as_str()));
        record.insert("member_id".into(), Value::from(member));
        record.insert("summary".into(), value(row, 2)?);
        if row.get::<_, bool>(3)? {
            record.insert("handed_over".into(), Value::from(true));
        }
        put_moved(
            db,
            "hub_space_copies",
            &key,
            Some(&SpaceId::from(space)),
            &record,
        )?;
    }
    let mut statement = db.prepare("SELECT space_id,member_id,keeps FROM hub_kept_removed")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let parts: [String; 3] = [row.get(0)?, row.get(1)?, row.get(2)?];
        let key = Key::of(&parts.each_ref().map(String::as_str));
        let [space_id, member_id, keeps] = parts;
        let record = serde_json::json!({
            "space_id": space_id, "member_id": member_id, "keeps": keeps,
        });
        put_moved(db, "hub_kept_removed", &key, None, &record)?;
    }
    let mut statement = db.prepare("SELECT number,member_id,space_id,reserved FROM hub_numbers")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let number: i64 = row.get(0)?;
        let mut record = serde_json::json!({
            "number": number, "member_id": row.get::<_, String>(1)?,
        });
        if let Some(space) = row.get::<_, Option<String>>(2)? {
            record["space_id"] = Value::from(space);
        }
        if let Some(reserved) = row.get::<_, Option<i64>>(3)? {
            record["reserved"] = Value::from(reserved);
        }
        put_moved(
            db,
            "hub_numbers",
            &Key::new(number.to_string()),
            None,
            &record,
        )?;
    }
    let mut statement = db.prepare("SELECT member_id,number FROM hub_reserved_numbers")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (member, number): (String, i64) = (row.get(0)?, row.get(1)?);
        let key = Key::of(&[&member, &number.to_string()]);
        let record = serde_json::json!({ "member_id": member, "number": number });
        put_moved(db, "hub_reserved_numbers", &key, None, &record)?;
    }
    Ok(())
}

/// Append a record for each repository a machine registers and each number
/// the hub holds for repositories, before their tables go.
pub(super) fn move_repositories(db: &Connection) -> Result<()> {
    let mut statement =
        db.prepare("SELECT member_id,repository_id,number,summary FROM hub_repositories")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (member, repository): (String, String) = (row.get(0)?, row.get(1)?);
        let key = Key::of(&[&member, &repository]);
        let mut record = serde_json::json!({
            "member_id": member, "repository_id": repository, "summary": value(row, 3)?,
        });
        if let Some(number) = row.get::<_, Option<i64>>(2)? {
            record["number"] = Value::from(number);
        }
        put_moved(db, "hub_repositories", &key, None, &record)?;
    }
    let mut statement =
        db.prepare("SELECT number,origin,member_id,repository_id FROM hub_repository_numbers")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let number: i64 = row.get(0)?;
        let mut record = serde_json::json!({ "number": number });
        for (at, field) in [(1, "origin"), (2, "member_id"), (3, "repository_id")] {
            if let Some(text) = row.get::<_, Option<String>>(at)? {
                record[field] = Value::from(text);
            }
        }
        put_moved(
            db,
            "hub_repository_numbers",
            &Key::new(number.to_string()),
            None,
            &record,
        )?;
    }
    Ok(())
}

/// Append a record for each pooled task, receipt, claim, pooled job and
/// removed job, before their tables go.
pub(super) fn move_pool(db: &Connection) -> Result<()> {
    let mut statement =
        db.prepare("SELECT space_id,number,granted_to,granted_at,task,record FROM hub_pool")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let space: String = row.get(0)?;
        let mut record = object(row, 5)?;
        record.insert("space_id".into(), Value::from(space.as_str()));
        record.insert("number".into(), Value::from(row.get::<_, i64>(1)?));
        let granted: (Option<String>, Option<i64>) = (row.get(2)?, row.get(3)?);
        if let (Some(machine), Some(at)) = granted {
            record.insert(
                "grant".into(),
                serde_json::json!({ "machine": machine, "at": at }),
            );
        }
        record.insert("task".into(), value(row, 4)?);
        let key = Key::new(space.as_str());
        put_moved(db, "hub_pool", &key, Some(&SpaceId::from(space)), &record)?;
    }
    let mut statement = db.prepare("SELECT space_id,member_id FROM hub_pool_receipts")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (space, member): (String, String) = (row.get(0)?, row.get(1)?);
        let key = Key::of(&[&space, &member]);
        let record = serde_json::json!({ "space_id": space, "member_id": member });
        put_moved(
            db,
            "hub_pool_receipts",
            &key,
            Some(&SpaceId::from(space)),
            &record,
        )?;
    }
    let mut statement = db.prepare("SELECT space_id,step,repository_id FROM hub_pool_claims")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (space, step): (String, String) = (row.get(0)?, row.get(1)?);
        let mut record = serde_json::json!({ "space_id": space, "step": step });
        if let Some(repository) = row.get::<_, Option<String>>(2)? {
            record["repository_id"] = Value::from(repository);
        }
        let key = Key::new(space.as_str());
        put_moved(
            db,
            "hub_pool_claims",
            &key,
            Some(&SpaceId::from(space)),
            &record,
        )?;
    }
    let mut statement = db.prepare("SELECT space_id,origin,handle,record FROM hub_pool_jobs")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let space: String = row.get(0)?;
        let mut record = object(row, 3)?;
        record.insert("space_id".into(), Value::from(space.as_str()));
        record.insert("origin".into(), Value::from(row.get::<_, String>(1)?));
        record.insert("handle".into(), Value::from(row.get::<_, String>(2)?));
        let key = Key::new(space.as_str());
        put_moved(
            db,
            "hub_pool_jobs",
            &key,
            Some(&SpaceId::from(space)),
            &record,
        )?;
    }
    let mut statement = db.prepare("SELECT origin,handle,record FROM hub_pool_gone_jobs")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (origin, handle): (String, String) = (row.get(0)?, row.get(1)?);
        let mut record = object(row, 2)?;
        let key = Key::of(&[&origin, &handle]);
        record.insert("origin".into(), Value::from(origin));
        record.insert("handle".into(), Value::from(handle));
        put_moved(db, "hub_pool_gone_jobs", &key, None, &record)?;
    }
    Ok(())
}

/// Append a record for each member, before its table goes.
pub(super) fn move_members(db: &Connection) -> Result<()> {
    let mut statement = db
        .prepare("SELECT id,number,kind,public_key,battery,availability,record FROM hub_members")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let id: String = row.get(0)?;
        let mut record = object(row, 6)?;
        record.insert("id".into(), Value::from(id.as_str()));
        if let Some(number) = row.get::<_, Option<i64>>(1)? {
            record.insert("number".into(), Value::from(number));
        }
        record.insert("kind".into(), Value::from(row.get::<_, String>(2)?));
        record.insert("public_key".into(), Value::from(row.get::<_, String>(3)?));
        if let Some(battery) = row.get::<_, Option<bool>>(4)? {
            record.insert("battery".into(), Value::from(battery));
        }
        record.insert("availability".into(), Value::from(row.get::<_, String>(5)?));
        put_moved(db, "hub_members", &Key::new(id), None, &record)?;
    }
    Ok(())
}

/// The JSON that column `at` of `row` holds, null for none.
fn value(row: &Row<'_>, at: usize) -> Result<Value> {
    let text: Option<String> = row.get(at)?;
    Ok(text
        .map(|text| serde_json::from_str(&text))
        .transpose()?
        .unwrap_or(Value::Null))
}

/// The JSON object column `at` of `row` holds.
fn object(row: &Row<'_>, at: usize) -> Result<Map<String, Value>> {
    let value: Value = serde_json::from_str(&row.get::<_, String>(at)?)?;
    let Value::Object(object) = value else {
        bail!("a record that is no JSON object");
    };
    Ok(object)
}
