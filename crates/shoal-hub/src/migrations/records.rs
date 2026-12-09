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
    let query = "SELECT space_id,number,created_at FROM hub_escalated_threads";
    each_row(db, query, |row| {
        let (space, number, created_at): (String, i64, i64) =
            (row.get(0)?, row.get(1)?, row.get(2)?);
        let key = Key::of(&[&space, &number.to_string(), &created_at.to_string()]);
        let record = serde_json::json!({
            "space_id": space, "number": number, "created_at": created_at,
        });
        let space = SpaceId::from(space);
        put_moved(db, "hub_escalated_threads", &key, Some(&space), &record)
    })
}

fn move_nonces(db: &Connection) -> Result<()> {
    each_row(
        db,
        "SELECT nonce,expires_at FROM hub_forward_nonces",
        |row| {
            let (nonce, expires_at): (String, i64) = (row.get(0)?, row.get(1)?);
            let record = serde_json::json!({ "nonce": nonce, "expires_at": expires_at });
            put_moved(db, "hub_forward_nonces", &Key::new(nonce), None, &record)
        },
    )
}

fn move_known_tree(db: &Connection) -> Result<()> {
    each_row(db, "SELECT tree FROM hub_known_tree", |row| {
        let tree = Value::Object(object(row, 0)?);
        put_moved(db, "hub_known_tree", &Key::new("tree"), None, &tree)
    })
}

fn move_job_reruns(db: &Connection) -> Result<()> {
    let query = "SELECT run_url,job_id,member_id,record FROM hub_ci_job_reruns";
    each_row(db, query, |row| {
        let (run, job, member): (String, i64, String) = (row.get(0)?, row.get(1)?, row.get(2)?);
        let mut record = object(row, 3)?;
        let key = Key::of(&[&run, &job.to_string()]);
        record.insert("run".into(), Value::from(run));
        record.insert("job".into(), Value::from(job));
        record.insert("member_id".into(), Value::from(member));
        put_moved(db, "hub_ci_job_reruns", &key, None, &record)
    })
}

/// Append a record for each overlapping pair and each of its deliveries,
/// before their tables go.
pub(super) fn move_overlaps(db: &Connection) -> Result<()> {
    move_overlap_pairs(db)?;
    move_overlap_deliveries(db)
}

fn move_overlap_pairs(db: &Connection) -> Result<()> {
    let query = "SELECT url,first_id,second_id,told,record FROM hub_issue_overlaps";
    each_row(db, query, |row| {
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
        put_moved(db, "hub_issue_overlaps", &key, None, &record)
    })
}

fn move_overlap_deliveries(db: &Connection) -> Result<()> {
    let query = "SELECT url,first_id,second_id,recipient FROM hub_issue_overlap_deliveries";
    each_row(db, query, |row| {
        let parts: [String; 4] = [row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?];
        let key = Key::of(&parts.each_ref().map(String::as_str));
        let [url, first_id, second_id, recipient] = parts;
        let record = serde_json::json!({
            "url": url, "first_id": first_id, "second_id": second_id, "recipient": recipient,
        });
        put_moved(db, "hub_issue_overlap_deliveries", &key, None, &record)
    })
}

/// Append a record for each of the hub's copies of the shared items and of
/// the copies a machine agreed on, before their tables go.
pub(super) fn move_shared_items(db: &Connection) -> Result<()> {
    move_hub_copies(db)?;
    move_agreed_copies(db)
}

fn move_hub_copies(db: &Connection) -> Result<()> {
    each_row(
        db,
        "SELECT kind,key,value,revision FROM hub_shared_items",
        |row| {
            let (kind, key): (String, String) = (row.get(0)?, row.get(1)?);
            let item_key = Key::of(&[&kind, &key]);
            let record = serde_json::json!({
                "kind": kind, "key": key, "value": value(row, 2)?, "revision": row.get::<_, i64>(3)?,
            });
            put_moved(db, "hub_shared_items", &item_key, None, &record)
        },
    )
}

fn move_agreed_copies(db: &Connection) -> Result<()> {
    each_row(
        db,
        "SELECT kind,key,value,record FROM shared_items",
        |row| {
            let (kind, key): (String, String) = (row.get(0)?, row.get(1)?);
            let mut record = object(row, 3)?;
            let item_key = Key::of(&[&kind, &key]);
            record.insert("value".into(), value(row, 2)?);
            record.insert("kind".into(), Value::from(kind));
            record.insert("key".into(), Value::from(key));
            put_moved(db, "shared_items", &item_key, None, &record)
        },
    )
}

/// Append a record for each alert number the hub keeps or holds back and
/// each copy of a machine's alert, before their tables go.
pub(super) fn move_alerts(db: &Connection) -> Result<()> {
    move_alert_numbers(db)?;
    move_freed_alert_numbers(db)?;
    move_user_alerts(db)
}

fn move_alert_numbers(db: &Connection) -> Result<()> {
    each_row(
        db,
        "SELECT number,member_id,spare FROM hub_alert_numbers",
        |row| {
            let number: i64 = row.get(0)?;
            let mut record =
                serde_json::json!({ "number": number, "member_id": row.get::<_, String>(1)? });
            if row.get::<_, bool>(2)? {
                record["spare"] = Value::from(true);
            }
            let key = Key::new(number.to_string());
            put_moved(db, "hub_alert_numbers", &key, None, &record)
        },
    )
}

fn move_freed_alert_numbers(db: &Connection) -> Result<()> {
    each_row(
        db,
        "SELECT number,freed_at FROM hub_freed_alert_numbers",
        |row| {
            let (number, freed_at): (i64, i64) = (row.get(0)?, row.get(1)?);
            let record = serde_json::json!({ "number": number, "freed_at": freed_at });
            let key = Key::new(number.to_string());
            put_moved(db, "hub_freed_alert_numbers", &key, None, &record)
        },
    )
}

fn move_user_alerts(db: &Connection) -> Result<()> {
    let query = "SELECT member_id,id,alert,read_marked,deleted,record FROM hub_user_alerts";
    each_row(db, query, |row| {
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
        put_moved(db, "hub_user_alerts", &key, None, &record)
    })
}

/// Append a record for each call the outbox keeps, before its table goes.
pub(super) fn move_outbox(db: &Connection) -> Result<()> {
    each_row(db, "SELECT seq,call FROM hub_outbox", |row| {
        let seq: i64 = row.get(0)?;
        let record = serde_json::json!({ "seq": seq, "call": value(row, 1)? });
        put_moved(db, "hub_outbox", &sequence_key(seq), None, &record)
    })
}

/// Append a record of whether this machine numbers its spaces from the
/// hub's sequence, of each spare and spent number and of each number kept
/// for an import, before their tables go.
pub(super) fn move_numbering(db: &Connection) -> Result<()> {
    move_numbering_mark(db)?;
    move_numbers_of(db, "hub_numbering_spares")?;
    move_numbers_of(db, "hub_numbering_spent")?;
    move_kept_numbers(db)
}

fn move_numbering_mark(db: &Connection) -> Result<()> {
    if !shoal_store::exists(db, "SELECT 1 FROM hub_numbering", [])? {
        return Ok(());
    }
    let record = serde_json::json!({});
    put_moved(db, "hub_numbering", &Key::new("numbering"), None, &record)
}

/// Append a record for each number of `table`, a table of numbers alone,
/// into the kind of its name.
fn move_numbers_of(db: &Connection, table: &str) -> Result<()> {
    each_row(db, &format!("SELECT number FROM {table}"), |row| {
        let number: i64 = row.get(0)?;
        let record = serde_json::json!({ "number": number });
        put_moved(db, table, &Key::new(number.to_string()), None, &record)
    })
}

fn move_kept_numbers(db: &Connection) -> Result<()> {
    each_row(db, "SELECT space_id,record FROM hub_kept_numbers", |row| {
        let space: String = row.get(0)?;
        let mut record = object(row, 1)?;
        record.insert("space_id".into(), Value::from(space.as_str()));
        let key = Key::new(space.as_str());
        let space = SpaceId::from(space);
        put_moved(db, "hub_kept_numbers", &key, Some(&space), &record)
    })
}

/// Append a record of the hub's key pair and of this machine's membership,
/// before their tables go.
pub(super) fn move_identities(db: &Connection) -> Result<()> {
    move_hub_key(db)?;
    move_membership(db)
}

fn move_hub_key(db: &Connection) -> Result<()> {
    each_row(db, "SELECT record FROM hub_identity", |row| {
        let record = Value::Object(object(row, 0)?);
        put_moved(db, "hub_identity", &Key::new("hub_key"), None, &record)
    })
}

fn move_membership(db: &Connection) -> Result<()> {
    let query = "SELECT url,connect,revoked,record FROM hub_membership";
    each_row(db, query, |row| {
        let mut record = object(row, 3)?;
        // The table's CHECK kept exactly one of the URL and the command.
        let through = match row.get::<_, Option<String>>(0)? {
            Some(url) => serde_json::json!({ "url": url }),
            None => serde_json::json!({ "command": value(row, 1)? }),
        };
        record.insert("through".into(), through);
        if row.get::<_, bool>(2)? {
            record.insert("revoked".into(), Value::from(true));
        }
        put_moved(db, "hub_membership", &Key::new("membership"), None, &record)
    })
}

/// Append a record for what each dark machine lagged, had busy and had
/// tried, and for each call the hub holds, before their tables go.
pub(super) fn move_dark_and_queue(db: &Connection) -> Result<()> {
    move_dark_lags(db)?;
    move_dark_spaces(db, "hub_dark_busy", |_, space| Key::new(space))?;
    move_dark_spaces(db, "hub_dark_tried", |member, space| {
        Key::of(&[member, space])
    })?;
    move_queue(db)
}

fn move_dark_lags(db: &Connection) -> Result<()> {
    each_row(
        db,
        "SELECT space_id,member_id,record FROM hub_dark_lags",
        |row| {
            let (space, member): (String, String) = (row.get(0)?, row.get(1)?);
            let mut record = object(row, 2)?;
            let key = Key::new(space.as_str());
            record.insert("space_id".into(), Value::from(space));
            record.insert("member_id".into(), Value::from(member));
            put_moved(db, "hub_dark_lags", &key, None, &record)
        },
    )
}

/// Append a record for each space of a dark machine that `table` holds,
/// under the key `key` makes of the machine and the space.
fn move_dark_spaces(db: &Connection, table: &str, key: fn(&str, &str) -> Key) -> Result<()> {
    each_row(
        db,
        &format!("SELECT space_id,member_id FROM {table}"),
        |row| {
            let (space, member): (String, String) = (row.get(0)?, row.get(1)?);
            let key = key(&member, &space);
            let record = serde_json::json!({ "space_id": space, "member_id": member });
            put_moved(db, table, &key, None, &record)
        },
    )
}

fn move_queue(db: &Connection) -> Result<()> {
    let query = "SELECT seq,member_id,call,record,expires_at,delivering FROM hub_queue";
    each_row(db, query, |row| {
        let seq: i64 = row.get(0)?;
        let mut record = object(row, 3)?;
        record.insert("seq".into(), Value::from(seq));
        record.insert("member_id".into(), Value::from(row.get::<_, String>(1)?));
        record.insert("call".into(), value(row, 2)?);
        record.insert("expires_at".into(), Value::from(row.get::<_, i64>(4)?));
        if row.get::<_, bool>(5)? {
            record.insert("delivering".into(), Value::from(true));
        }
        put_moved(db, "hub_queue", &sequence_key(seq), None, &record)
    })
}

/// Append a record for each span a machine was there and each setting a
/// machine fetched from another's command, before their tables go.
pub(super) fn move_presence_and_fetches(db: &Connection) -> Result<()> {
    move_presence(db)?;
    move_value_fetches(db)
}

fn move_presence(db: &Connection) -> Result<()> {
    let query = "SELECT member_id,started_at,ended_at FROM hub_presence";
    each_row(db, query, |row| {
        let (member, started_at, ended_at): (String, i64, i64) =
            (row.get(0)?, row.get(1)?, row.get(2)?);
        let key = Key::of(&[&member, &started_at.to_string()]);
        let record = serde_json::json!({
            "member_id": member, "started_at": started_at, "ended_at": ended_at,
        });
        put_moved(db, "hub_presence", &key, None, &record)
    })
}

fn move_value_fetches(db: &Connection) -> Result<()> {
    let query = "SELECT requester,machine,setting,record FROM hub_value_fetches";
    each_row(db, query, |row| {
        let parts: [String; 3] = [row.get(0)?, row.get(1)?, row.get(2)?];
        let key = Key::of(&parts.each_ref().map(String::as_str));
        let [requester, machine, setting] = parts;
        let mut record = object(row, 3)?;
        record.insert("requester".into(), Value::from(requester));
        record.insert("machine".into(), Value::from(machine));
        record.insert("setting".into(), Value::from(setting));
        put_moved(db, "hub_value_fetches", &key, None, &record)
    })
}

/// Append a record for each machine's claim of a space ID and of the last
/// revision the hub took, before their tables go.
pub(super) fn move_space_claims(db: &Connection) -> Result<()> {
    move_claims_of_spaces(db)?;
    move_last_revision(db)
}

fn move_claims_of_spaces(db: &Connection) -> Result<()> {
    let query = "SELECT space_id,member_id,record FROM hub_space_claims";
    each_row(db, query, |row| {
        let (space, member): (String, String) = (row.get(0)?, row.get(1)?);
        let mut record = object(row, 2)?;
        let key = Key::new(space.as_str());
        record.insert("space_id".into(), Value::from(space.as_str()));
        record.insert("member_id".into(), Value::from(member));
        let space = SpaceId::from(space);
        put_moved(db, "hub_space_claims", &key, Some(&space), &record)
    })
}

fn move_last_revision(db: &Connection) -> Result<()> {
    let Some(revision) = last_rowid(db, "hub_revisions")? else {
        return Ok(());
    };
    let record = serde_json::json!({ "revision": revision });
    put_moved(db, "hub_revisions", &Key::new("latest"), None, &record)
}

/// Append a record for each operation of the hub's operations tables, with
/// the last ID each table gave, before the tables go.
pub(super) fn move_operations(db: &Connection) -> Result<()> {
    for table in [
        "hub_member_operations",
        "hub_directory_operations",
        "hub_machine_operations",
    ] {
        move_operations_of(db, table)?;
        if let Some(last) = last_rowid(db, table)? {
            shoal_store::kind_ids::moved(db, table, last)?;
        }
    }
    Ok(())
}

/// Append a record for each operation of `table`, into the kind of its
/// name.
fn move_operations_of(db: &Connection, table: &str) -> Result<()> {
    let query = format!("SELECT id,subject,kind,state,claim,record,created_at FROM {table}");
    each_row(db, &query, |row| {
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
        put_moved(db, table, &sequence_key(id), None, &operation)
    })
}

/// Append a record for each listed space, copy, removed space a machine
/// keeps, number the hub keeps and number a machine reserves, before their
/// tables go.
pub(super) fn move_directory(db: &Connection) -> Result<()> {
    move_listings(db)?;
    move_copies(db)?;
    move_kept_removed(db)?;
    move_space_numbers(db)?;
    move_reserved_numbers(db)
}

fn move_listings(db: &Connection) -> Result<()> {
    let query = "SELECT space_id,member_id,summary,record FROM hub_spaces";
    each_row(db, query, |row| {
        let (space, member): (String, String) = (row.get(0)?, row.get(1)?);
        let mut record = object(row, 3)?;
        record.insert("space_id".into(), Value::from(space.as_str()));
        record.insert("member_id".into(), Value::from(member));
        record.insert("summary".into(), value(row, 2)?);
        let key = Key::new(space.as_str());
        put_moved(db, "hub_spaces", &key, Some(&SpaceId::from(space)), &record)
    })
}

fn move_copies(db: &Connection) -> Result<()> {
    let query = "SELECT space_id,member_id,summary,handed_over,record FROM hub_space_copies";
    each_row(db, query, |row| {
        let (space, member): (String, String) = (row.get(0)?, row.get(1)?);
        let mut record = object(row, 4)?;
        let key = Key::of(&[&space, &member]);
        record.insert("space_id".into(), Value::from(space.as_str()));
        record.insert("member_id".into(), Value::from(member));
        record.insert("summary".into(), value(row, 2)?);
        if row.get::<_, bool>(3)? {
            record.insert("handed_over".into(), Value::from(true));
        }
        let space = SpaceId::from(space);
        put_moved(db, "hub_space_copies", &key, Some(&space), &record)
    })
}

fn move_kept_removed(db: &Connection) -> Result<()> {
    let query = "SELECT space_id,member_id,keeps FROM hub_kept_removed";
    each_row(db, query, |row| {
        let parts: [String; 3] = [row.get(0)?, row.get(1)?, row.get(2)?];
        let key = Key::of(&parts.each_ref().map(String::as_str));
        let [space_id, member_id, keeps] = parts;
        let record = serde_json::json!({
            "space_id": space_id, "member_id": member_id, "keeps": keeps,
        });
        put_moved(db, "hub_kept_removed", &key, None, &record)
    })
}

fn move_space_numbers(db: &Connection) -> Result<()> {
    let query = "SELECT number,member_id,space_id,reserved FROM hub_numbers";
    each_row(db, query, |row| {
        let number: i64 = row.get(0)?;
        let mut record = serde_json::json!({
            "number": number, "member_id": row.get::<_, String>(1)?,
        });
        // The table's CHECK kept a space or a reserved number, not both.
        let (space, reserved) = (
            row.get::<_, Option<String>>(2)?,
            row.get::<_, Option<i64>>(3)?,
        );
        if let Some(space) = space {
            record["kept_for"] = serde_json::json!({ "space": space });
        } else if let Some(reserved) = reserved {
            record["kept_for"] = serde_json::json!({ "in_place_of": reserved });
        }
        put_moved(
            db,
            "hub_numbers",
            &Key::new(number.to_string()),
            None,
            &record,
        )
    })
}

fn move_reserved_numbers(db: &Connection) -> Result<()> {
    each_row(
        db,
        "SELECT member_id,number FROM hub_reserved_numbers",
        |row| {
            let (member, number): (String, i64) = (row.get(0)?, row.get(1)?);
            let key = Key::of(&[&member, &number.to_string()]);
            let record = serde_json::json!({ "member_id": member, "number": number });
            put_moved(db, "hub_reserved_numbers", &key, None, &record)
        },
    )
}

/// Append a record for each repository a machine registers and each number
/// the hub holds for repositories, before their tables go.
pub(super) fn move_repositories(db: &Connection) -> Result<()> {
    move_registered_repositories(db)?;
    move_repository_numbers(db)
}

fn move_registered_repositories(db: &Connection) -> Result<()> {
    let query = "SELECT member_id,repository_id,number,summary FROM hub_repositories";
    each_row(db, query, |row| {
        let (member, repository): (String, String) = (row.get(0)?, row.get(1)?);
        let key = Key::of(&[&member, &repository]);
        let mut record = serde_json::json!({
            "member_id": member, "repository_id": repository, "summary": value(row, 3)?,
        });
        if let Some(number) = row.get::<_, Option<i64>>(2)? {
            record["number"] = Value::from(number);
        }
        put_moved(db, "hub_repositories", &key, None, &record)
    })
}

fn move_repository_numbers(db: &Connection) -> Result<()> {
    let query = "SELECT number,origin,member_id,repository_id FROM hub_repository_numbers";
    each_row(db, query, |row| {
        let number: i64 = row.get(0)?;
        // The table's CHECK kept an origin, or else a machine's repository.
        let stands_for = match row.get::<_, Option<String>>(1)? {
            Some(origin) => serde_json::json!({ "origin": origin }),
            None => serde_json::json!({ "lone": {
                "member": row.get::<_, String>(2)?,
                "repository": row.get::<_, String>(3)?,
            } }),
        };
        let record = serde_json::json!({ "number": number, "stands_for": stands_for });
        let key = Key::new(number.to_string());
        put_moved(db, "hub_repository_numbers", &key, None, &record)
    })
}

/// Append a record for each pooled task, receipt, claim, pooled job and
/// removed job, before their tables go.
pub(super) fn move_pool(db: &Connection) -> Result<()> {
    move_pooled_tasks(db)?;
    move_pool_receipts(db)?;
    move_pool_claims(db)?;
    move_pooled_jobs(db)?;
    move_gone_jobs(db)
}

fn move_pooled_tasks(db: &Connection) -> Result<()> {
    let query = "SELECT space_id,number,granted_to,granted_at,task,record FROM hub_pool";
    each_row(db, query, |row| {
        let space: String = row.get(0)?;
        let mut record = object(row, 5)?;
        record.insert("space_id".into(), Value::from(space.as_str()));
        record.insert("number".into(), Value::from(row.get::<_, i64>(1)?));
        let granted: (Option<String>, Option<i64>) = (row.get(2)?, row.get(3)?);
        if let (Some(machine), Some(at)) = granted {
            let grant = serde_json::json!({ "machine": machine, "at": at });
            record.insert("grant".into(), grant);
        }
        record.insert("task".into(), value(row, 4)?);
        let key = Key::new(space.as_str());
        put_moved(db, "hub_pool", &key, Some(&SpaceId::from(space)), &record)
    })
}

fn move_pool_receipts(db: &Connection) -> Result<()> {
    each_row(
        db,
        "SELECT space_id,member_id FROM hub_pool_receipts",
        |row| {
            let (space, member): (String, String) = (row.get(0)?, row.get(1)?);
            let key = Key::of(&[&space, &member]);
            let record = serde_json::json!({ "space_id": space, "member_id": member });
            let space = SpaceId::from(space);
            put_moved(db, "hub_pool_receipts", &key, Some(&space), &record)
        },
    )
}

fn move_pool_claims(db: &Connection) -> Result<()> {
    let query = "SELECT space_id,step,repository_id FROM hub_pool_claims";
    each_row(db, query, |row| {
        let (space, step): (String, String) = (row.get(0)?, row.get(1)?);
        let mut record = serde_json::json!({ "space_id": space, "step": step });
        if let Some(repository) = row.get::<_, Option<String>>(2)? {
            record["repository_id"] = Value::from(repository);
        }
        let key = Key::new(space.as_str());
        let space = SpaceId::from(space);
        put_moved(db, "hub_pool_claims", &key, Some(&space), &record)
    })
}

fn move_pooled_jobs(db: &Connection) -> Result<()> {
    let query = "SELECT space_id,origin,handle,record FROM hub_pool_jobs";
    each_row(db, query, |row| {
        let space: String = row.get(0)?;
        let mut record = object(row, 3)?;
        record.insert("space_id".into(), Value::from(space.as_str()));
        record.insert("origin".into(), Value::from(row.get::<_, String>(1)?));
        record.insert("handle".into(), Value::from(row.get::<_, String>(2)?));
        let key = Key::new(space.as_str());
        let space = SpaceId::from(space);
        put_moved(db, "hub_pool_jobs", &key, Some(&space), &record)
    })
}

fn move_gone_jobs(db: &Connection) -> Result<()> {
    each_row(
        db,
        "SELECT origin,handle,record FROM hub_pool_gone_jobs",
        |row| {
            let (origin, handle): (String, String) = (row.get(0)?, row.get(1)?);
            let mut record = object(row, 2)?;
            let key = Key::of(&[&origin, &handle]);
            record.insert("origin".into(), Value::from(origin));
            record.insert("handle".into(), Value::from(handle));
            put_moved(db, "hub_pool_gone_jobs", &key, None, &record)
        },
    )
}

/// Append a record for each member, before its table goes.
pub(super) fn move_members(db: &Connection) -> Result<()> {
    let query = "SELECT id,number,kind,public_key,battery,availability,record FROM hub_members";
    each_row(db, query, |row| {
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
        put_moved(db, "hub_members", &Key::new(id), None, &record)
    })
}

/// Run `copy` on each row `query` reads from `db`.
fn each_row(
    db: &Connection,
    query: &str,
    mut copy: impl FnMut(&Row<'_>) -> Result<()>,
) -> Result<()> {
    let mut statement = db.prepare(query)?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        copy(row)?;
    }
    Ok(())
}

/// The key of the record a table numbered `seq`, padded so that the keys
/// sort as the numbers do.
fn sequence_key(seq: i64) -> Key {
    Key::new(format!("{seq:020}"))
}

/// The last row ID the `AUTOINCREMENT` of `table` gave, none before its
/// first.
fn last_rowid(db: &Connection, table: &str) -> Result<Option<i64>> {
    let query = "SELECT seq FROM sqlite_sequence WHERE name=?1";
    Ok(db.query_row(query, [table], |row| row.get(0)).optional()?)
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
