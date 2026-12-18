//! The service over stand-ins for the rest of the daemon, which the links'
//! tests build. Each interface is `Absent` unless the fixture's records
//! stand in for it or a test supplies it.
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
};

use anyhow::{Context, Result};
use shoal_core::config::{Config, Effective, repo::ConfigLayers};
use shoal_daemon_base::{
    Absent, config_state::ConfigState, file_access::FileAccess, forge_access::ForgeAccess,
    gates::Gates, notifications::Notifications, operations::Operations, signals::Signals,
};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{
    hub::directory::Directory,
    model::{Repository, Space, Workspace},
    paths::Paths,
    space_names::SpaceSelector,
};
use shoal_store::Store;
use shoal_store::test_support::seeds;

use crate::{
    Links,
    daemon::{
        Agents, Alerts, Approvals, Conflicts, Daemon, Gate, Hub, IssueBlockers, Leftovers,
        Messages, Permissions, Progress, Relay, Repositories, Reviews, Routing, Scope, Settings,
        Spaces, Usage,
    },
};

mod agents;
pub mod alerts;
mod conflicts;
mod coordinators;
pub mod fixture;
mod hub;
mod leftovers;
mod messages;
mod permissions;
pub mod ready_marks;
mod records;
mod repositories;
mod reviews;
mod settings;
mod spaces;
pub mod tree;
mod usage;

pub use records::StandInRecords;

/// The links' service over `store` and the global config `text`, its
/// operations' files under `root`, with records that take every link
/// change.
pub fn service(root: &std::path::Path, store: Store, text: &str) -> Arc<Links> {
    service_over(root, store, text, StandInRecords::default())
}

/// The links' service as [`service`] builds it, over `records`.
pub fn service_over(
    root: &std::path::Path,
    store: Store,
    text: &str,
    records: StandInRecords,
) -> Arc<Links> {
    let gates = Arc::new(Gates::default());
    let config = Arc::new(ConfigState::new(
        shoal_core::test_support::global_config(text),
        Default::default(),
    ));
    let forges = ForgeAccess::without_proxies(store.clone(), gates.clone(), config.clone());
    let signals = Arc::new(Signals::default());
    let claims = shoal_daemon_base::claims::Claims::new(store.clone(), signals.clone());
    Arc::new(Links::new(
        store.clone(),
        gates.clone(),
        Default::default(),
        Arc::new(claims),
        config,
        Arc::new(Notifications::new(store.clone())),
        signals,
        Arc::new(FileAccess::default()),
        Arc::new(forges),
        Arc::new(Operations::new(
            Paths::for_test(root),
            gates,
            store,
            shoal_daemon_base::operations::Records {
                reverts: Arc::new(records::WorkerRecords),
                pull_openings: Arc::new(records::WorkerRecords),
                preparations: Arc::new(records::WorkerRecords),
                ..Default::default()
            },
        )),
        Arc::new(records),
        Default::default(),
    ))
}

/// Record `workspace` and its repository in `store`.
pub async fn record(store: &Store, workspace: &Workspace) {
    let recorded = workspace.clone();
    store
        .write(move |tx| {
            let id = recorded.repository_id().as_str();
            let repository = shoal_protocol::test_support::repository(id, &recorded.path);
            seeds::repository(tx, &repository)?;
            seeds::workspace(tx, &recorded)?;
            Ok(())
        })
        .await
        .unwrap();
}

/// The daemon as the links' tests see it: what a test records of its
/// workspaces, repositories, config and agents stands in for the spaces,
/// the repositories, the settings and the agents, and it records the syncs
/// requested.
#[derive(Default)]
pub struct StandIn {
    pub permissions: Option<shoal_protocol::config::permissions::PermissionsConfig>,
    pub review_required: bool,
    /// The workspaces requests come from.
    pub workspaces: Vec<Workspace>,
    /// The chats requests come from.
    pub chats: Vec<Space>,
    pub repositories: Vec<Repository>,
    /// The config every space's settings resolve under.
    pub config: Option<Config>,
    /// The config file each repository tracks, which its settings take over
    /// `config`.
    pub repository_files: HashMap<RepositoryId, String>,
    /// The spaces whose agent runs.
    pub agents: Mutex<HashSet<SpaceId>>,
    /// The repositories a sync was requested of, in order.
    pub sync_requests: Mutex<Vec<RepositoryId>>,
    /// The hub's directory of the other machines' spaces; none for a
    /// machine that joined no network, an error for a hub it cannot reach.
    pub hub: Option<Result<Directory, String>>,
    /// The workspaces whose worktree moved away from its recorded path.
    pub moved: HashSet<SpaceId>,
    /// The alerts sent, in order.
    pub told: Mutex<Vec<alerts::Told>>,
    /// What the review sync delivers of each space's PRs.
    pub synced: HashMap<SpaceId, shoal_forge::updates::ReviewSync>,
}

impl StandIn {
    /// The workspace or chat `selector` names by its ID.
    fn selected_space(&self, selector: &SpaceSelector) -> Result<Space> {
        let id = selector.given_id().context(NOT_RECORDED)?;
        self.recorded_space(id).context(NOT_RECORDED)
    }

    /// Refuses a workspace whose worktree moved away from its recorded path.
    fn ensure_in_place(&self, id: &SpaceId) -> Result<()> {
        anyhow::ensure!(!self.moved.contains(id), "the worktree moved");
        Ok(())
    }

    /// The recorded workspace or chat `id`.
    fn recorded_space(&self, id: &SpaceId) -> Option<Space> {
        let workspace = self.workspaces.iter().find(|workspace| workspace.id == *id);
        let chat = || self.chats.iter().find(|chat| chat.id == *id).cloned();
        workspace.cloned().map(Space::from).or_else(chat)
    }

    /// The settings under the config the test gave.
    fn given_settings(&self) -> Result<Effective> {
        (self.config.as_ref().context(NOT_RECORDED)?).resolve(&ConfigLayers::default())
    }

    /// The settings of the repository `id`, under its tracked file where
    /// the test gave one.
    fn settings_of(&self, id: &RepositoryId) -> Result<Effective> {
        let Some(file) = self.repository_files.get(id) else {
            return self.given_settings();
        };
        let layers = ConfigLayers {
            worktree_file: shoal_core::config::repo::parse(file)?,
            ..ConfigLayers::default()
        };
        (self.config.as_ref().context(NOT_RECORDED)?).resolve(&layers)
    }
}

/// What a test reached that it did not record.
const NOT_RECORDED: &str = "the test recorded no such workspace, repository or config";

impl Daemon for StandIn {
    fn spaces(&self) -> &dyn Spaces {
        self
    }

    fn conflicts(&self) -> &dyn Conflicts {
        self
    }

    fn progress(&self) -> &dyn Progress {
        &Absent
    }

    fn issue_blockers(&self) -> &dyn IssueBlockers {
        &Absent
    }

    fn leftovers(&self) -> &dyn Leftovers {
        self
    }

    fn usage(&self) -> &dyn Usage {
        self
    }

    fn repositories(&self) -> &dyn Repositories {
        self
    }

    fn settings(&self) -> &dyn Settings {
        self
    }

    fn agents(&self) -> &dyn Agents {
        self
    }

    fn messages(&self) -> &dyn Messages {
        self
    }

    fn hub(&self) -> &dyn Hub {
        self
    }

    fn relay(&self) -> &dyn Relay {
        &Absent
    }

    fn routing(&self) -> &dyn Routing {
        &Absent
    }

    fn scope(&self) -> &dyn Scope {
        &Absent
    }

    fn permissions(&self) -> &dyn Permissions {
        self
    }

    fn approvals(&self) -> &dyn Approvals {
        &Absent
    }

    fn alerts(&self) -> &dyn Alerts {
        self
    }

    fn coordinators(&self) -> &dyn shoal_daemon_base::notifications::Coordinators {
        &coordinators::NoCoordinators
    }

    fn gate(&self) -> &dyn Gate {
        &Absent
    }

    fn reviews(&self) -> &dyn Reviews {
        self
    }
}
