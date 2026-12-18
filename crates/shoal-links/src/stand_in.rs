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

pub fn service(root: &std::path::Path, store: Store, text: &str) -> Arc<Links> {
    service_over(root, store, text, StandInRecords::default())
}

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

#[derive(Default)]
pub struct StandIn {
    pub permissions: Option<shoal_protocol::config::permissions::PermissionsConfig>,
    pub review_required: bool,
    pub workspaces: Vec<Workspace>,
    pub chats: Vec<Space>,
    pub repositories: Vec<Repository>,
    pub config: Option<Config>,
    pub repository_files: HashMap<RepositoryId, String>,
    pub agents: Mutex<HashSet<SpaceId>>,
    pub sync_requests: Mutex<Vec<RepositoryId>>,
    pub hub: Option<Result<Directory, String>>,
    pub moved: HashSet<SpaceId>,
    pub told: Mutex<Vec<alerts::Told>>,
    /// What the review sync delivers of each space's PRs.
    pub synced: HashMap<SpaceId, shoal_forge::updates::ReviewSync>,
}

impl StandIn {
    fn selected_space(&self, selector: &SpaceSelector) -> Result<Space> {
        let id = selector.given_id().context(NOT_RECORDED)?;
        self.recorded_space(id).context(NOT_RECORDED)
    }

    fn ensure_in_place(&self, id: &SpaceId) -> Result<()> {
        anyhow::ensure!(!self.moved.contains(id), "the worktree moved");
        Ok(())
    }

    fn recorded_space(&self, id: &SpaceId) -> Option<Space> {
        let workspace = self.workspaces.iter().find(|workspace| workspace.id == *id);
        let chat = || self.chats.iter().find(|chat| chat.id == *id).cloned();
        workspace.cloned().map(Space::from).or_else(chat)
    }

    fn given_settings(&self) -> Result<Effective> {
        (self.config.as_ref().context(NOT_RECORDED)?).resolve(&ConfigLayers::default())
    }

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
