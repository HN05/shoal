//! Another watcher starts for each one whose process is gone, so a killed
//! watcher costs its place no close.
use crate::kind_references::{self, OfSpace};
use std::{collections::BTreeMap, sync::Arc, time::Duration};

use anyhow::{Context as _, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    processes::Identity,
    sessions::{HostName, PlaceWatch},
    space_names::SpaceSelector,
};
use shoal_store::kinds::Reference;
use shoal_store::{Key, State, Write};

use crate::{Agents, daemon::Daemon, log, paths::Paths, process::identity};

/// A killed process changes nothing the store reports.
const SWEEP_INTERVAL: Duration = Duration::from_secs(30);

impl Agents {
    pub async fn watch_place(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        watch: PlaceWatch,
    ) -> Result<()> {
        let id = daemon.spaces().select_space_id(selector).await?;
        self.store
            .write(move |tx| {
                record(tx, &id, &watch);
                Ok(())
            })
            .await
    }

    /// A later watcher of the place keeps its own record.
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
            .write(move |tx| {
                forget(tx, &workspace, &place, &watcher);
                Ok(())
            })
            .await
    }

    /// Names the process `start` returns in the watch's record at once: until
    /// the new watcher records itself, the gone one's record would start
    /// another each sweep. A start that fails leaves its record for the next
    /// sweep.
    pub async fn restart_missing_watchers(
        &self,
        start: impl Fn(&SpaceId, &PlaceWatch) -> Result<Identity>,
    ) -> Result<()> {
        for (workspace, watch) in watches(&self.store.state()) {
            if !gone(&watch.watcher) {
                continue;
            }
            match start(&workspace, &watch) {
                Ok(started) => {
                    (self.store)
                        .write(move |tx| {
                            replace_watcher(tx, &workspace, &watch, &started);
                            Ok(())
                        })
                        .await?;
                }
                Err(error) => log!("restart a place watcher: {error:#}"),
            }
        }
        Ok(())
    }
}

/// A test daemon, whose workers are fakes, starts none.
pub async fn run(agents: Arc<Agents>) {
    if agents.operations.fakes() {
        return;
    }
    loop {
        let restarting = agents
            .restart_missing_watchers(|workspace, watch| start(&agents.paths, workspace, watch));
        let restarted = agents.slow_record.pass("place watchers", restarting).await;
        if let Err(error) = restarted {
            log!("read the place watchers: {error:#}");
        }
        tokio::time::sleep(SWEEP_INTERVAL).await;
    }
}

/// One that cannot be read is taken as running, since a second watcher of the
/// place would only double its polls.
fn gone(watcher: &Identity) -> bool {
    identity::alive(watcher).is_ok_and(|alive| !alive)
}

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

fn record(tx: &Write<'_>, workspace: &SpaceId, watch: &PlaceWatch) {
    tx.put(&WatchWriter::new(), StoredWatch::of(workspace, watch));
}

fn forget(tx: &Write<'_>, workspace: &SpaceId, place: &Place, watcher: &Identity) {
    let recorded = recorded_watch(&tx.state(), workspace, place).map(StoredWatch::watcher);
    if recorded.is_some_and(|recorded| same(&recorded, watcher)) {
        tx.remove(&WatchWriter::new(), &place.key(workspace));
    }
}

/// A watcher that recorded itself since keeps its record, whose other fields
/// may have changed since `watch` was read.
fn replace_watcher(tx: &Write<'_>, workspace: &SpaceId, watch: &PlaceWatch, started: &Identity) {
    let state = tx.state();
    let Some(recorded) = recorded_watch(&state, workspace, &Place::of(watch)) else {
        return;
    };
    if !same(&recorded.watcher(), &watch.watcher) {
        return;
    }
    tx.put(&WatchWriter::new(), recorded.watched_by(started));
}

fn same(recorded: &Identity, watcher: &Identity) -> bool {
    recorded.pid == watcher.pid && recorded.birth == watcher.birth
}

fn recorded_watch<'s>(
    state: &'s State,
    workspace: &SpaceId,
    place: &Place,
) -> Option<&'s StoredWatch> {
    state.get::<WatchKind>(&place.key(workspace))
}

shoal_store::stored_record! {
    pub(crate) WatchKind(StoredWatch) kind place_watchers {
        const REFERENCES: &'static [Reference<StoredWatch>] = &[kind_references::space()];

        fn key(watch: &StoredWatch) -> Key {
            watch.place().key(&watch.space_id)
        }

        fn space(watch: &StoredWatch) -> Option<SpaceId> {
            Some(watch.space_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = WatchWriter;
    samples = vec![
        StoredWatch {
            space_id: SpaceId::from("space-0"),
            host: HostName::Zmx,
            server: "default".into(),
            place: "demo".into(),
            instance: Some("16435:1795721037".into()),
            kept_at: Some("abc123".into()),
            env: [("ZMX_SESSION".to_owned(), "demo".to_owned())].into(),
            watcher_pid: 4242,
            watcher_birth: "1795721037".into(),
        },
        StoredWatch {
            space_id: SpaceId::from("space-0"),
            host: HostName::Tmux,
            server: "default".into(),
            place: "demo".into(),
            instance: None,
            kept_at: None,
            env: BTreeMap::new(),
            watcher_pid: 4243,
            watcher_birth: "1795721038".into(),
        },
        StoredWatch {
            space_id: SpaceId::from("space-0"),
            host: HostName::Herdr,
            server: "default".into(),
            place: "demo".into(),
            instance: None,
            kept_at: None,
            env: BTreeMap::new(),
            watcher_pid: 4244,
            watcher_birth: "1795721038".into(),
        },
        StoredWatch {
            space_id: SpaceId::from("space-0"),
            host: HostName::Rex,
            server: "default".into(),
            place: "demo".into(),
            instance: None,
            kept_at: None,
            env: BTreeMap::new(),
            watcher_pid: 4245,
            watcher_birth: "1795721038".into(),
        },
        StoredWatch {
            space_id: SpaceId::from("space-0"),
            host: HostName::Zellij,
            server: "default".into(),
            place: "demo".into(),
            instance: None,
            kept_at: None,
            env: BTreeMap::new(),
            watcher_pid: 4246,
            watcher_birth: "1795721038".into(),
        },
        StoredWatch {
            space_id: SpaceId::from("space-0"),
            host: HostName::Terminal,
            server: "default".into(),
            place: "demo".into(),
            instance: None,
            kept_at: None,
            env: BTreeMap::new(),
            watcher_pid: 4247,
            watcher_birth: "1795721038".into(),
        },
    ];
}

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredWatch {
    space_id: SpaceId,
    host: HostName,
    server: String,
    place: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    instance: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    kept_at: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    env: BTreeMap<String, String>,
    watcher_pid: u32,
    watcher_birth: String,
}

impl OfSpace for StoredWatch {
    fn space_id(&self) -> &SpaceId {
        &self.space_id
    }
}

impl StoredWatch {
    fn of(workspace: &SpaceId, watch: &PlaceWatch) -> Self {
        Self {
            space_id: workspace.clone(),
            host: watch.host,
            server: watch.server.clone(),
            place: watch.place.clone(),
            instance: watch.instance.clone(),
            kept_at: watch.kept_at.clone(),
            env: watch.env.clone(),
            watcher_pid: watch.watcher.pid,
            watcher_birth: watch.watcher.birth.clone(),
        }
    }

    fn watched_by(&self, started: &Identity) -> Self {
        Self {
            watcher_pid: started.pid,
            watcher_birth: started.birth.clone(),
            ..self.clone()
        }
    }

    fn watcher(&self) -> Identity {
        Identity {
            pid: self.watcher_pid,
            birth: self.watcher_birth.clone(),
            unique: None,
        }
    }

    fn place(&self) -> Place {
        Place {
            host: self.host,
            server: self.server.clone(),
            place: self.place.clone(),
        }
    }

    fn watch(&self) -> PlaceWatch {
        PlaceWatch {
            host: self.host,
            server: self.server.clone(),
            place: self.place.clone(),
            instance: self.instance.clone(),
            kept_at: self.kept_at.clone(),
            env: self.env.clone(),
            watcher: self.watcher(),
        }
    }
}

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

    fn key(&self, workspace: &SpaceId) -> Key {
        let host = self.host.to_string();
        Key::of(&[workspace.as_str(), &host, &self.server, &self.place])
    }
}

fn watches(state: &State) -> Vec<(SpaceId, PlaceWatch)> {
    (state.all::<WatchKind>())
        .map(|watch| (watch.space_id.clone(), watch.watch()))
        .collect()
}

#[cfg(test)]
mod tests;
