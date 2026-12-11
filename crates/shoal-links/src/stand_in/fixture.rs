//! The links' service over a temporary store and a stand-in daemon, with a
//! checkout of the repository `repo` that the stand-in registers.
use std::{
    path::PathBuf,
    sync::{Arc, LazyLock},
};

use anyhow::Result;
use shoal_core::test_support::{git, global_config, repository};
use shoal_forge::updates::Snapshot;
use shoal_forge_types::{
    items::link::{ItemKind, LinkKind, Selection},
    updates::{SnapshotState, Update},
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    events::EventDetails,
    links::pr::{Registration, RegistrationKind},
    model::{Space, SpaceLinks, Workspace},
    time::UnixTime,
};
use shoal_store::{Store, test_support::seeds};

use super::{StandIn, StandInRecords, service_over};
use crate::{Links, wait::branch_report::BranchReport};

/// A forge that serves nothing, so a lookup of any of its items fails at
/// once.
static UNSERVED: LazyLock<shoal_forge::test_support::Server> =
    LazyLock::new(|| shoal_forge::test_support::Server::start(|_| (404, Vec::new(), Vec::new())));

/// The URL of the item at `path` in the repository on a forge that serves
/// nothing.
pub fn unserved_item(path: &str) -> String {
    format!("http://{}/team/repo/{path}", UNSERVED.host)
}

/// An open item whose one comment reads `message`.
pub fn commented(message: &str) -> Snapshot {
    let record = serde_json::json!({"comments": {"one": {"fingerprint": message}},
        "checks": {}, "conflict": null, "errors": {}});
    (serde_json::from_value::<Snapshot>(record).unwrap()).with_state(Some(SnapshotState::Open))
}

/// An item in `state` whose record, as a store keeps it, is `record`.
pub fn stored(state: SnapshotState, record: serde_json::Value) -> Snapshot {
    (serde_json::from_value::<Snapshot>(record).unwrap()).with_state(Some(state))
}

pub struct Fixture {
    pub root: tempfile::TempDir,
    pub store: Store,
    pub links: Arc<Links>,
    pub daemon: StandIn,
    /// The registered checkout of `repo`.
    pub checkout: PathBuf,
    /// The global config's text.
    config: String,
}

/// The store under `root`, as each start of the daemon opens it.
async fn open(root: &std::path::Path) -> Store {
    let path = root.join("state.db");
    let opened = shoal_store::test_support::unsynced_store_with(path, crate::migrations::TESTED);
    opened.await.unwrap()
}

impl Fixture {
    /// The service under the global config `config`, whose records take
    /// every link change and whose spaces are all at the top of the tree.
    pub async fn new(config: &str) -> Self {
        let records = StandInRecords {
            tree: Box::new(super::tree::Apart),
            ..StandInRecords::default()
        };
        Self::over(config, records).await
    }

    /// The service under the global config `config`, over `records`.
    pub async fn over(config: &str, records: StandInRecords) -> Self {
        let root = tempfile::tempdir().unwrap();
        let store = open(root.path()).await;
        let checkout = repository(root.path(), "repo");
        let registered = shoal_protocol::test_support::repository("repo", &checkout);
        let recorded = registered.clone();
        let seed = move |tx: &shoal_store::Write<'_>| seeds::repository(tx, &recorded);
        store.write(seed).await.unwrap();
        let links = service_over(root.path(), store.clone(), config, records);
        let daemon = StandIn {
            repositories: vec![registered],
            config: Some(global_config(config)),
            ..StandIn::default()
        };
        Self {
            root,
            store,
            links,
            daemon,
            checkout,
            config: config.to_owned(),
        }
    }

    /// Start the service again over the store it left, with `records`, as a
    /// restart of the daemon does.
    pub async fn restart(&mut self, records: StandInRecords) {
        self.store.shutdown().await;
        self.store = open(self.root.path()).await;
        let (root, store) = (self.root.path(), self.store.clone());
        self.links = service_over(root, store, &self.config, records);
    }

    /// Give the checkout the remote `origin` at `url`.
    pub fn origin(&self, url: &str) {
        git(&self.checkout, &["remote", "add", "origin", url]);
    }

    /// Record a workspace `id` of the repository on the new branch
    /// `branch`, whose worktree is a linked worktree of the checkout.
    pub async fn workspace(&mut self, id: &str, branch: &str) -> Workspace {
        let path = self.root.path().join(id);
        let added = [
            "worktree",
            "add",
            "-q",
            "-b",
            branch,
            path.to_str().unwrap(),
        ];
        git(&self.checkout, &added);
        let workspace = shoal_protocol::test_support::workspace(id, "repo", branch, &path);
        let recorded = workspace.clone();
        let seed = move |tx: &shoal_store::Write<'_>| seeds::workspace(tx, &recorded).map(drop);
        self.store.write(seed).await.unwrap();
        self.daemon.workspaces.push(workspace.clone());
        workspace
    }

    /// Record a chat `id` in `mode`, in the repository or else in none.
    pub async fn chat(&mut self, id: &str, repository: Option<&str>, mode: &str) -> Space {
        let path = match repository {
            Some(_) => self.checkout.clone(),
            None => self.root.path().to_path_buf(),
        };
        let chat = shoal_protocol::test_support::chat(id, repository, mode, &path);
        let recorded = chat.clone();
        let seed = move |tx: &shoal_store::Write<'_>| seeds::chat(tx, &recorded).map(drop);
        self.store.write(seed).await.unwrap();
        self.daemon.chats.push(chat.clone());
        chat
    }

    /// The links the store records of the space `id`.
    pub fn space_links(&self, id: &SpaceId) -> SpaceLinks {
        crate::linked::space_links(&self.store.state(), id).unwrap()
    }

    /// The events the journal records of the space `id`, oldest first.
    pub async fn events(&self, id: &SpaceId) -> Vec<EventDetails> {
        let id = id.clone();
        let read = move |db: &shoal_store::Read<'_>| {
            shoal_store::test_support::journal::space_events(db, &id)
        };
        self.store.read(read).await.unwrap()
    }

    /// Have the space `id` watch the item at `url`.
    pub async fn watch(&self, id: &SpaceId, url: &str) {
        let id = id.clone();
        let registration = Registration {
            kind: RegistrationKind::Watch {
                urls: vec![url.parse().unwrap()],
                merged_head: None,
            },
            error: None,
        };
        let watch = move |tx: &shoal_store::Write<'_>| {
            crate::pr::store_registration(tx, &id, Some(&registration));
            Ok(())
        };
        self.store.write(watch).await.unwrap();
    }

    /// Record `observations` of the space `id`'s items as a background poll
    /// does.
    pub async fn record_background(&self, id: &SpaceId, observations: Vec<(String, Snapshot)>) {
        let recorded = self
            .links
            .record_background_activity(&self.daemon, id, observations);
        recorded.await.map(drop).unwrap();
    }

    /// Record `observations` of the space `id`'s items as a watch's own poll
    /// of `selection` does, returning the updates it reports.
    pub async fn record_activity(
        &self,
        id: &SpaceId,
        observations: Vec<(String, Snapshot)>,
        selection: &Selection,
    ) -> Result<Vec<Update>> {
        (self.record_activity_at(id, observations, selection, UnixTime::now())).await
    }

    /// [`Self::record_activity`] for a poll that began at `at`.
    pub async fn record_activity_at(
        &self,
        id: &SpaceId,
        observations: Vec<(String, Snapshot)>,
        selection: &Selection,
        at: UnixTime,
    ) -> Result<Vec<Update>> {
        let start = self.links.poll_start_at(at);
        let report = BranchReport::Conflicts;
        let recorded =
            (self.links).record_observed(&self.daemon, id, observations, selection, report, start);
        recorded.await
    }

    /// Acknowledge the delivery of `updates` to the space `id`.
    pub async fn acknowledge(&self, id: &SpaceId, updates: &[Update]) {
        let selector = shoal_protocol::space_names::SpaceSelector::id(id);
        let deliveries = updates
            .iter()
            .map(|update| update.delivery.clone())
            .collect();
        let acknowledged = (self.links).acknowledge_pr_updates(&self.daemon, &selector, deliveries);
        acknowledged.await.unwrap();
    }

    /// [`Self::record_activity`] for a watch of the space's PRs.
    pub async fn record_pr_activity(
        &self,
        id: &SpaceId,
        observations: Vec<(String, Snapshot)>,
    ) -> Result<Vec<Update>> {
        let prs = Selection {
            kind: Some(LinkKind::Pr),
            input: None,
        };
        self.record_activity(id, observations, &prs).await
    }

    /// The activity on the PRs the space `id` links as assigned still to
    /// deliver.
    pub async fn pending_pr_activity(&self, id: &SpaceId) -> Result<Vec<Update>> {
        let assigned = crate::linked::assigned_items(&self.store.state(), id, Some(ItemKind::Pr))?;
        let urls: Vec<_> = assigned.iter().map(ToString::to_string).collect();
        self.links.pending_activity(id, &urls).await
    }

    /// Whether the journal records any item activity of the space `id`.
    pub async fn item_activity_recorded(&self, id: &SpaceId) -> bool {
        let events = self.events(id).await;
        let kind = shoal_daemon_base::events::EventKind::ItemActivity;
        events.iter().any(|details| details.kind() == kind)
    }
}
