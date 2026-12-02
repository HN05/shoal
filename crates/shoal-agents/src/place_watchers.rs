//! The watchers that close places with their workspaces, as each records
//! itself, and another watcher for each one whose process is gone, so a
//! killed watcher costs its place no close.
use shoal_daemon_base::slow_record;
use std::{collections::BTreeMap, sync::Arc, time::Duration};

use anyhow::{Context as _, Result};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    processes::Identity,
    sessions::{HostName, PlaceWatch},
    space_names::SpaceSelector,
};
use shoal_store::Write;
use shoal_store::records::Json;

use crate::{Agents, daemon::Daemon, log, paths::Paths, process::identity};

/// How often the daemon looks for watchers that are gone: a killed process
/// changes nothing the store reports.
const SWEEP_INTERVAL: Duration = Duration::from_secs(30);

impl Agents {
    /// Record `watch`, whose watcher closes a place with the workspace
    /// `selector` names, in place of an earlier watcher of that place.
    pub async fn watch_place(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        watch: PlaceWatch,
    ) -> Result<()> {
        let id = daemon.spaces().space(selector).await?.id.clone();
        self.store.write(move |db| record(db, &id, &watch)).await
    }

    /// Forget the watch of `place` on `server` of `host` for `workspace`
    /// while `watcher` is the one recorded: a later watcher of the place
    /// keeps its own.
    pub async fn unwatch_place(
        &self,
        workspace: SpaceId,
        host: HostName,
        server: String,
        place: String,
        watcher: Identity,
    ) -> Result<()> {
        let place = Place {
            host,
            server,
            place,
        };
        (self.store)
            .write(move |db| forget(db, &workspace, &place, &watcher))
            .await
    }

    /// Start another watcher with `start` for each recorded watch whose
    /// watcher's process is gone, and name the process `start` returns in
    /// its record at once: until the new watcher records itself, the gone
    /// one's record would start another each sweep. A start that fails
    /// leaves its record for the next sweep.
    pub async fn restart_missing_watchers(
        &self,
        start: impl Fn(&SpaceId, &PlaceWatch) -> Result<Identity>,
    ) -> Result<()> {
        for (workspace, watch) in self.store.read(watches).await? {
            if !gone(&watch.watcher) {
                continue;
            }
            match start(&workspace, &watch) {
                Ok(started) => {
                    (self.store)
                        .write(move |db| replace_watcher(db, &workspace, &watch, &started))
                        .await?;
                }
                Err(error) => log!("restart a place watcher: {error:#}"),
            }
        }
        Ok(())
    }
}

/// Restart the watchers that are gone, every [`SWEEP_INTERVAL`]. A test
/// daemon, whose workers are fakes, starts none.
pub async fn run(agents: Arc<Agents>) {
    if agents.operations.fakes() {
        return;
    }
    loop {
        let restarting = agents
            .restart_missing_watchers(|workspace, watch| start(&agents.paths, workspace, watch));
        let restarted = slow_record::pass("place watchers", restarting).await;
        if let Err(error) = restarted {
            log!("read the place watchers: {error:#}");
        }
        tokio::time::sleep(SWEEP_INTERVAL).await;
    }
}

/// Whether `watcher`'s process has ended. One that cannot be read is taken
/// as running, since a second watcher of the place would only double its
/// polls.
fn gone(watcher: &Identity) -> bool {
    identity::alive(watcher).is_ok_and(|alive| !alive)
}

/// Start a watcher for `watch` of `workspace`, detached from the daemon,
/// with the host variables the gone one ran with in place of the daemon's
/// own, and return its process.
fn start(paths: &Paths, workspace: &SpaceId, watch: &PlaceWatch) -> Result<Identity> {
    use crate::workers::{Worker, detached_command, internal_command};
    use std::process::Stdio;

    let argv = internal_command(
        paths,
        false,
        Worker::PlaceWatch {
            host: watch.host,
            workspace,
            place: &watch.place,
            instance: watch.instance.as_deref(),
            kept_at: watch.kept_at.as_deref(),
        },
    )?;
    let mut command = detached_command(&argv);
    for name in crate::terminal::place_variable_names(watch.host) {
        command.env_remove(name);
    }
    let mut child = command
        .envs(&watch.env)
        .current_dir(&paths.home)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .with_context(|| format!("start the watcher of {} place {}", watch.host, watch.place))?;
    let started = child
        .id()
        .and_then(|pid| identity::capture(pid).ok().flatten());
    tokio::spawn(async move {
        let _ = child.wait().await;
    });
    started.context("identify the started watcher")
}

/// Record `watch` for `workspace`, replacing the record of the place's
/// earlier watcher with its variables.
fn record(db: &Write<'_>, workspace: &SpaceId, watch: &PlaceWatch) -> Result<()> {
    let place = Place::of(watch);
    db.execute(
        "INSERT INTO place_watchers(space_id,host,server,place,record) VALUES (?1,?2,?3,?4,?5)
         ON CONFLICT(space_id,host,server,place) DO UPDATE SET record=excluded.record",
        params![
            workspace,
            place.host,
            place.server,
            place.place,
            StoredWatch::of(watch)
        ],
    )?;
    Ok(())
}

fn forget(db: &Write<'_>, workspace: &SpaceId, place: &Place, watcher: &Identity) -> Result<()> {
    if recorded_watcher(db, workspace, place)?.is_some_and(|recorded| same(&recorded, watcher)) {
        db.execute(
            "DELETE FROM place_watchers WHERE space_id=?1 AND host=?2 AND server=?3 AND place=?4",
            params![workspace, place.host, place.server, place.place],
        )?;
    }
    Ok(())
}

/// Name `started` the watcher of `watch` while its record still names the
/// gone one: a watcher that recorded itself since keeps its record. The
/// rest of the record stays as it is now, which may have changed since
/// `watch` was read.
fn replace_watcher(
    db: &Write<'_>,
    workspace: &SpaceId,
    watch: &PlaceWatch,
    started: &Identity,
) -> Result<()> {
    let place = Place::of(watch);
    let Some(recorded) = recorded_watch(db, workspace, &place)? else {
        return Ok(());
    };
    if !same(&recorded.watcher(), &watch.watcher) {
        return Ok(());
    }
    db.execute(
        "UPDATE place_watchers SET record=?5
         WHERE space_id=?1 AND host=?2 AND server=?3 AND place=?4",
        params![
            workspace,
            place.host,
            place.server,
            place.place,
            Json::<WatchRecord>::new(recorded.watched_by(started))
        ],
    )?;
    Ok(())
}

/// Whether the recorded watcher is `watcher`, by the process ID and birth
/// its record keeps.
fn same(recorded: &Identity, watcher: &Identity) -> bool {
    recorded.pid == watcher.pid && recorded.birth == watcher.birth
}

/// The watcher recorded for `place` of `workspace`.
fn recorded_watcher(
    db: &Connection,
    workspace: &SpaceId,
    place: &Place,
) -> Result<Option<Identity>> {
    Ok(recorded_watch(db, workspace, place)?.map(|recorded| recorded.watcher()))
}

/// The record of the watcher of `place` of `workspace`.
fn recorded_watch(
    db: &Connection,
    workspace: &SpaceId,
    place: &Place,
) -> Result<Option<StoredWatch>> {
    let record = db
        .query_row(
            "SELECT record FROM place_watchers
             WHERE space_id=?1 AND host=?2 AND server=?3 AND place=?4",
            params![workspace, place.host, place.server, place.place],
            |row| row.get::<_, Json<WatchRecord>>(0),
        )
        .optional()?;
    Ok(record.map(Json::into_inner))
}

shoal_store::stored_record! {
    /// What a place's watcher runs with, and its process.
    pub WatchRecord(StoredWatch) in place_watchers.record;
    schema = crate::SCHEMA;
    samples = vec![
        StoredWatch {
            instance: Some("16435:1795721037".into()),
            kept_at: Some("abc123".into()),
            env: [("ZMX_SESSION".to_owned(), "demo".to_owned())].into(),
            watcher_pid: 4242,
            watcher_birth: "1795721037".into(),
        },
        StoredWatch {
            instance: None,
            kept_at: None,
            env: BTreeMap::new(),
            watcher_pid: 4243,
            watcher_birth: "1795721038".into(),
        },
    ];
}

/// What a watcher's row keeps of its [`PlaceWatch`] beside the place.
#[derive(Serialize, Deserialize, JsonSchema)]
pub struct StoredWatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    instance: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    kept_at: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    env: BTreeMap<String, String>,
    watcher_pid: u32,
    watcher_birth: String,
}

impl StoredWatch {
    fn of(watch: &PlaceWatch) -> Json<WatchRecord> {
        Json::new(Self {
            instance: watch.instance.clone(),
            kept_at: watch.kept_at.clone(),
            env: watch.env.clone(),
            watcher_pid: watch.watcher.pid,
            watcher_birth: watch.watcher.birth.clone(),
        })
    }

    /// It, with `started` as its watcher.
    fn watched_by(self, started: &Identity) -> Self {
        Self {
            watcher_pid: started.pid,
            watcher_birth: started.birth.clone(),
            ..self
        }
    }

    fn watcher(&self) -> Identity {
        Identity {
            pid: self.watcher_pid,
            birth: self.watcher_birth.clone(),
            unique: None,
        }
    }

    /// The watch of `place` this keeps.
    fn watch(self, place: Place) -> PlaceWatch {
        let watcher = self.watcher();
        PlaceWatch {
            host: place.host,
            server: place.server,
            place: place.place,
            instance: self.instance,
            kept_at: self.kept_at,
            env: self.env,
            watcher,
        }
    }
}

/// A watched place as its record's key names it: servers number places
/// alike.
struct Place {
    host: HostName,
    server: String,
    place: String,
}

impl Place {
    fn of(watch: &PlaceWatch) -> Self {
        Self {
            host: watch.host,
            server: watch.server.clone(),
            place: watch.place.clone(),
        }
    }
}

/// Each recorded watch, with the workspace it closes a place with.
fn watches(db: &Connection) -> Result<Vec<(SpaceId, PlaceWatch)>> {
    let mut statement =
        db.prepare("SELECT space_id,host,server,place,record FROM place_watchers ORDER BY rowid")?;
    let rows = statement.query_map([], |row| {
        let place = Place {
            host: row.get("host")?,
            server: row.get("server")?,
            place: row.get("place")?,
        };
        let record: Json<WatchRecord> = row.get("record")?;
        Ok((
            row.get::<_, SpaceId>("space_id")?,
            record.into_inner().watch(place),
        ))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

#[cfg(test)]
mod tests;
