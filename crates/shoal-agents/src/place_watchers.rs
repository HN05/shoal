//! The watchers that close places with their workspaces, as each records
//! itself, and another watcher for each one whose process is gone, so a
//! killed watcher costs its place no close.
use shoal_daemon_base::slow_record;
use std::{collections::BTreeMap, sync::Arc, time::Duration};

use anyhow::{Context as _, Result};
use rusqlite::{Connection, params};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    processes::Identity,
    sessions::{HostName, PlaceWatch},
    space_names::SpaceSelector,
};
use shoal_store::Write;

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
        "DELETE FROM place_watchers WHERE space_id=?1 AND host=?2 AND server=?3 AND place=?4",
        params![workspace, place.host, place.server, place.place],
    )?;
    db.execute(
        "INSERT INTO place_watchers
         (space_id,host,server,place,instance,kept_at,watcher_pid,watcher_birth)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
        params![
            workspace,
            place.host,
            place.server,
            place.place,
            watch.instance,
            watch.kept_at,
            watch.watcher.pid,
            watch.watcher.birth
        ],
    )?;
    let mut insert = db.prepare(
        "INSERT INTO place_watcher_env(space_id,host,server,place,name,value)
         VALUES (?1,?2,?3,?4,?5,?6)",
    )?;
    for (name, value) in &watch.env {
        insert.execute(params![
            workspace,
            place.host,
            place.server,
            place.place,
            name,
            value
        ])?;
    }
    Ok(())
}

fn forget(db: &Write<'_>, workspace: &SpaceId, place: &Place, watcher: &Identity) -> Result<()> {
    db.execute(
        "DELETE FROM place_watchers WHERE space_id=?1 AND host=?2 AND server=?3 AND place=?4
         AND watcher_pid=?5 AND watcher_birth=?6",
        params![
            workspace,
            place.host,
            place.server,
            place.place,
            watcher.pid,
            watcher.birth
        ],
    )?;
    Ok(())
}

/// Name `started` the watcher of `watch` while its record still names the
/// gone one: a watcher that recorded itself since keeps its record.
fn replace_watcher(
    db: &Write<'_>,
    workspace: &SpaceId,
    watch: &PlaceWatch,
    started: &Identity,
) -> Result<()> {
    let place = Place::of(watch);
    db.execute(
        "UPDATE place_watchers SET watcher_pid=?1, watcher_birth=?2
         WHERE space_id=?3 AND host=?4 AND server=?5 AND place=?6
         AND watcher_pid=?7 AND watcher_birth=?8",
        params![
            started.pid,
            started.birth,
            workspace,
            place.host,
            place.server,
            place.place,
            watch.watcher.pid,
            watch.watcher.birth
        ],
    )?;
    Ok(())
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
    let mut statement = db.prepare(
        "SELECT space_id,host,server,place,instance,kept_at,watcher_pid,watcher_birth
         FROM place_watchers ORDER BY rowid",
    )?;
    let rows = statement.query_map([], |row| {
        let watch = PlaceWatch {
            host: row.get("host")?,
            server: row.get("server")?,
            place: row.get("place")?,
            instance: row.get("instance")?,
            kept_at: row.get("kept_at")?,
            env: BTreeMap::new(),
            watcher: Identity {
                pid: row.get("watcher_pid")?,
                birth: row.get("watcher_birth")?,
                unique: None,
            },
        };
        Ok((row.get::<_, SpaceId>("space_id")?, watch))
    })?;
    let mut watches = rows.collect::<rusqlite::Result<Vec<_>>>()?;
    for (workspace, watch) in &mut watches {
        watch.env = environment(db, workspace, &Place::of(watch))?;
    }
    Ok(watches)
}

/// The host variables the watcher of `place` recorded.
fn environment(
    db: &Connection,
    workspace: &SpaceId,
    place: &Place,
) -> Result<BTreeMap<String, String>> {
    let mut statement = db.prepare(
        "SELECT name,value FROM place_watcher_env
         WHERE space_id=?1 AND host=?2 AND server=?3 AND place=?4",
    )?;
    let key = params![workspace, place.host, place.server, place.place];
    let rows = statement.query_map(key, |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

#[cfg(test)]
mod tests;
