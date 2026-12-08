//! Each migration builds its records as JSON in the shape the kinds had at
//! that migration, which later changes to the kinds' types leave alone.
use anyhow::{Result, bail};
use rusqlite::{Connection, Row};
use serde_json::{Map, Value};
use shoal_ids::space_ids::SpaceId;
use shoal_store::{Key, kinds::put_moved};

/// Append a record for each port core's table keeps, which stays, unread,
/// until the floor passes this migration.
pub(super) fn move_ports(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT workspace_id,name,port,env_var,record FROM ports")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (workspace, name): (String, String) = (row.get(0)?, row.get(1)?);
        let mut port = object(row, 4)?;
        if port.get("reason").is_some_and(Value::is_null) {
            port.remove("reason");
        }
        port.insert("workspace_id".into(), Value::from(workspace.as_str()));
        port.insert("name".into(), Value::from(name.as_str()));
        port.insert("port".into(), Value::from(row.get::<_, u16>(2)?));
        port.insert("env_var".into(), Value::from(row.get::<_, String>(3)?));
        let key = Key::of(&[&workspace, &name]);
        put_moved(db, "ports", &key, Some(&SpaceId::from(workspace)), &port)?;
    }
    Ok(())
}

/// Append a record for each pool and each lease core's tables keep, a
/// repository lease's with the checkout its own row kept. Core keeps its
/// tables, unread, until the floor passes this migration.
pub(super) fn move_resources(db: &Connection) -> Result<()> {
    move_pools(db)?;
    move_leases(db)
}

fn move_pools(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT scope,name,definition FROM resource_pools")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (scope, name): (String, String) = (row.get(0)?, row.get(1)?);
        let mut pool = object(row, 2)?;
        if pool.get("reason").is_some_and(Value::is_null) {
            pool.remove("reason");
        }
        pool.insert("scope".into(), Value::from(scope.as_str()));
        pool.insert("name".into(), Value::from(name.as_str()));
        put_moved(
            db,
            "resource_pools",
            &Key::of(&[&scope, &name]),
            None,
            &pool,
        )?;
    }
    Ok(())
}

fn move_leases(db: &Connection) -> Result<()> {
    let mut statement = db.prepare(
        "SELECT l.id,l.workspace_id,l.scope,l.pool,l.name,l.mode,l.acquirer,l.acquirer_id,
                l.record,r.repository_id,r.record
            FROM resource_leases l LEFT JOIN repository_resource_leases r ON r.lease_id=l.id",
    )?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (id, workspace): (String, String) = (row.get(0)?, row.get(1)?);
        let mut lease = object(row, 8)?;
        if lease.get("reason").is_some_and(Value::is_null) {
            lease.remove("reason");
        }
        lease.insert("id".into(), Value::from(id.as_str()));
        lease.insert("workspace_id".into(), Value::from(workspace.as_str()));
        for (name, at) in [("scope", 2), ("pool", 3), ("name", 4), ("mode", 5)] {
            lease.insert(name.into(), Value::from(row.get::<_, String>(at)?));
        }
        let acquirer = acquirer(&row.get::<_, String>(6)?, row.get(7)?)?;
        lease.insert("acquirer".into(), acquirer);
        if let Some(repository) = row.get::<_, Option<String>>(9)? {
            let mut checkout = object(row, 10)?;
            checkout.insert("id".into(), Value::from(repository));
            lease.insert("repository".into(), Value::Object(checkout));
        }
        let space = SpaceId::from(workspace);
        put_moved(db, "resource_leases", &Key::new(id), Some(&space), &lease)?;
    }
    Ok(())
}

/// Append a record for each simulator core's table keeps, which stays,
/// unread, until the floor passes this migration, and for each clean
/// request and container project, before their tables go.
pub(super) fn move_simulators_and_containers(db: &Connection) -> Result<()> {
    move_simulators(db)?;
    move_clean_requests(db)?;
    move_projects(db)
}

fn move_simulators(db: &Connection) -> Result<()> {
    let mut statement =
        db.prepare("SELECT id,state,workspace_id,last_workspace_id,record FROM simulators")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let id: String = row.get(0)?;
        let mut sim = object(row, 4)?;
        sim.retain(|_, value| !value.is_null());
        sim.insert("id".into(), Value::from(id.as_str()));
        sim.insert("state".into(), Value::from(row.get::<_, String>(1)?));
        let workspace: Option<String> = row.get(2)?;
        for (name, owner) in [
            ("workspace_id", &workspace),
            ("last_workspace_id", &row.get(3)?),
        ] {
            if let Some(owner) = owner {
                sim.insert(name.into(), Value::from(owner.as_str()));
            }
        }
        let space = workspace.map(SpaceId::from);
        put_moved(db, "simulators", &Key::new(id), space.as_ref(), &sim)?;
    }
    Ok(())
}

fn move_clean_requests(db: &Connection) -> Result<()> {
    let mut statement = db
        .prepare("SELECT id,request_id,workspace_id,status,record FROM simulator_clean_requests")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (request_id, workspace): (String, String) = (row.get(1)?, row.get(2)?);
        let mut request = object(row, 4)?;
        request.insert("id".into(), Value::from(row.get::<_, i64>(0)?));
        request.insert("request_id".into(), Value::from(request_id.as_str()));
        request.insert("workspace_id".into(), Value::from(workspace.as_str()));
        request.insert("status".into(), Value::from(row.get::<_, String>(3)?));
        let space = SpaceId::from(workspace);
        let key = Key::new(request_id);
        put_moved(db, "simulator_clean_requests", &key, Some(&space), &request)?;
    }
    let last = db.query_row(
        "SELECT seq FROM sqlite_sequence WHERE name='simulator_clean_requests'",
        [],
        |row| row.get::<_, i64>(0),
    );
    match last {
        Ok(id) => shoal_store::kind_ids::moved(db, "simulator_clean_requests", id),
        // No request was ever recorded.
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(()),
        Err(error) => Err(error.into()),
    }
}

fn move_projects(db: &Connection) -> Result<()> {
    let mut statement = db.prepare(
        "SELECT workspace_id,project,runtime,state,acquirer,for_agent,record
            FROM container_projects",
    )?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let workspace: String = row.get(0)?;
        let mut project = object(row, 6)?;
        project.retain(|_, value| !value.is_null());
        let acquirer_id = match project.remove("acquirer_id") {
            Some(Value::String(id)) => id,
            _ => bail!("the project of {workspace} names no acquirer"),
        };
        project.insert("workspace_id".into(), Value::from(workspace.as_str()));
        for (name, at) in [("project", 1), ("runtime", 2), ("state", 3)] {
            project.insert(name.into(), Value::from(row.get::<_, String>(at)?));
        }
        let acquirer = acquirer(&row.get::<_, String>(4)?, acquirer_id)?;
        project.insert("acquirer".into(), acquirer);
        if row.get::<_, bool>(5)? {
            project.insert("for_agent".into(), Value::from(true));
        }
        let space = SpaceId::from(workspace.clone());
        put_moved(
            db,
            "container_projects",
            &Key::new(workspace),
            Some(&space),
            &project,
        )?;
    }
    Ok(())
}

/// The acquirer a lease's `kind` and `id` columns name, as the record
/// holds it.
fn acquirer(kind: &str, id: String) -> Result<Value> {
    let mut acquirer = Map::new();
    acquirer.insert("kind".into(), Value::from(kind));
    match kind {
        "user" => {}
        "agent" => {
            acquirer.insert("space_id".into(), Value::from(id));
        }
        "demo" => {
            acquirer.insert("execution_id".into(), Value::from(id));
        }
        other => bail!("a lease's acquirer of no kind Shoal knows: {other}"),
    }
    Ok(Value::Object(acquirer))
}

/// The JSON object column `at` of `row` holds.
fn object(row: &Row<'_>, at: usize) -> Result<Map<String, Value>> {
    let value: Value = serde_json::from_str(&row.get::<_, String>(at)?)?;
    let Value::Object(object) = value else {
        bail!("a record that is no JSON object");
    };
    Ok(object)
}
