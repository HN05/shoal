use std::sync::Arc;

use shoal_daemon_base::callers::Caller;
use shoal_daemon_base::operations::fake::{self, Fake};
use shoal_daemon_base::operations::supervision::worker_id;
use shoal_forge_types::items::action::{Edit, MilestoneChange};
use shoal_forge_types::items::create::PullOptions;
use shoal_forge_types::items::item::{Item, ItemState, Opened};
use shoal_forge_types::items::link::ItemKind;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::links::OpenOutcome;
use shoal_protocol::links::pull_opening::{PullOpeningAction, PullOpeningEvent};
use shoal_protocol::model::Workspace;
use shoal_protocol::protocol::operations::Ended;
use shoal_protocol::space_names::SpaceSelector;
use shoal_store::operations::OperationId;

use super::operation;
use super::record::{PostedPull, PullOpeningRecord};
use crate::stand_in::{StandIn, StandInRecords, fixture::Fixture, tree::Apart};

/// A PR opening the user asked for, before its worker; one an agent asked
/// for, whose worker a cancel reached; one a restarted daemon resumed, whose
/// push the `push` permission holds; and three that posted their PR, whose
/// finishing edits between them take each shape of an edit.
pub(crate) fn samples() -> Vec<PullOpeningRecord> {
    let cancelled = PullOpeningRecord {
        scope: SpaceId::from("agent"),
        options: PullOptions {
            title: Some("Fix the login".to_owned()),
            labels: vec!["type/bug".to_owned()],
            ..PullOptions::default()
        },
        worker: Some("worker-1".to_owned()),
        cancelled: true,
        ..opening()
    };
    let held = PullOpeningRecord {
        push_held: true,
        resumed: true,
        ..opening()
    };
    let posted = |unfinished| PullOpeningRecord {
        posted: Some(PostedPull {
            number: 9,
            body: "Closes #4".to_owned(),
            unfinished,
        }),
        ..opening()
    };
    let labelled = posted(Some(Edit {
        base: Some("main".parse().expect("a branch name")),
        add_labels: vec!["type/bug".to_owned()],
        milestone: Some(MilestoneChange::Set("v2".to_owned())),
        ..Edit::default()
    }));
    let cleared = posted(Some(Edit {
        milestone: Some(MilestoneChange::Clear),
        ..Edit::default()
    }));
    vec![opening(), cancelled, held, labelled, cleared, posted(None)]
}

/// The PR opening of the workspace `work`, asked for by the user.
pub(crate) fn opening() -> PullOpeningRecord {
    PullOpeningRecord {
        workspace: SpaceId::from("work"),
        scope: SpaceId::root(),
        options: PullOptions::default(),
        push_held: false,
        worker: None,
        cancelled: false,
        resumed: false,
        posted: None,
    }
}

pub(crate) fn opened() -> OpenOutcome {
    OpenOutcome::Opened(Box::new(Opened {
        item: Item {
            kind: ItemKind::Pr,
            number: 9,
            url: "https://forge.example/team/repo/pulls/9".parse().unwrap(),
            title: "Fix the login".to_owned(),
            state: ItemState::Open,
            labels: Vec::new(),
            assignees: Vec::new(),
            milestone: None,
            pr: None,
        },
        created: true,
        linked: true,
        warnings: Vec::new(),
        blockers: Vec::new(),
    }))
}

/// A PR opening of the workspace `work`, started through the service with
/// fake workers.
pub(crate) struct Started {
    pub fixture: Fixture,
    /// The daemon the opening's owner tells of its end.
    pub daemon: Arc<StandIn>,
    pub workspace: Workspace,
    pub id: OperationId,
    pub operation: String,
}

impl Started {
    /// Start the opening the user asked for.
    pub async fn begin() -> Self {
        let mut fixture = Fixture::new("").await;
        let workspace = fixture.workspace("work", "topic").await;
        Self::begin_in(fixture, workspace, Caller::root()).await
    }

    /// Start the opening of `workspace` that `caller` asked for.
    pub async fn begin_in(fixture: Fixture, workspace: Workspace, caller: &Caller) -> Self {
        fixture.links.operations.fake_workers();
        let daemon = shared(&fixture, &[]);
        let selector = SpaceSelector::id(&workspace.id);
        let options = PullOptions::default();
        let operation = (fixture.links)
            .start_pull_opening(daemon.clone(), &selector, options, None, caller)
            .await
            .unwrap();
        let opening = operation::of_operation(&fixture.store.state(), &operation);
        let id = opening.unwrap().unwrap().id;
        Self {
            fixture,
            daemon,
            workspace,
            id,
            operation,
        }
    }

    /// The worker attempt `attempt`, once the registry starts it.
    pub async fn worker(&self, attempt: u64) -> Fake {
        let entry = self.fixture.links.operations.get(&self.operation).unwrap();
        let mut changed = entry.watch();
        let id = format!("{}/{attempt}", self.operation);
        loop {
            if let Some(worker) = fake::try_take(&id) {
                return worker;
            }
            changed.changed().await.unwrap();
        }
    }

    pub async fn step(
        &self,
        worker: &Fake,
        event: PullOpeningEvent,
    ) -> anyhow::Result<PullOpeningAction> {
        let worker = worker.order.id.clone();
        (self.fixture.links)
            .step_pull_opening(&*self.daemon, self.id, worker, event)
            .await
    }

    /// How the operation ended, its opening forgotten.
    pub async fn end(&self) -> Ended {
        let links = &self.fixture.links;
        let end = links.operations.ended(&self.operation).await.unwrap();
        let recorded = operation::recorded(&self.fixture.store.state(), self.id);
        assert!(recorded.unwrap().is_none());
        end
    }

    /// Restart the daemon, which resumes the opening for a caller that is
    /// an agent where `agents` names its space.
    pub async fn restart(mut self, agents: &[&SpaceId]) -> Self {
        let records = StandInRecords {
            tree: Box::new(Apart),
            ..StandInRecords::default()
        };
        self.fixture.restart(records).await;
        let links = &self.fixture.links;
        links.operations.fake_workers();
        links.claims.release_earlier_runs().await.unwrap();
        self.daemon = shared(&self.fixture, agents);
        links.resume_pull_openings(self.daemon.clone()).await;
        let resumed = operation::recorded(&self.fixture.store.state(), self.id);
        let worker = resumed.unwrap().unwrap().record.worker.unwrap();
        self.operation = worker_id(&worker).unwrap().0.to_owned();
        self
    }
}

/// A daemon over `fixture`'s workspaces, in which each of `agents` has an
/// agent.
fn shared(fixture: &Fixture, agents: &[&SpaceId]) -> Arc<StandIn> {
    let daemon = StandIn {
        workspaces: fixture.daemon.workspaces.clone(),
        ..StandIn::default()
    };
    (daemon.agents.lock().unwrap()).extend(agents.iter().copied().cloned());
    Arc::new(daemon)
}
