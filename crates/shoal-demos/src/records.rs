use std::collections::BTreeMap;

use anyhow::{Result, ensure};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::demos::{Launch, Preset, Running, Scheme, validate_name};
use shoal_protocol::events::{DemoEvent, SpaceEvent};
use shoal_protocol::sessions::Origin;
use shoal_protocol::space_names::SpaceName;
use shoal_store::kinds::{Index, OnRemove, Reference};
use shoal_store::watches::{Interest, Route};
use shoal_store::{Key, RecordedExecutionKind, State, Write};

use crate::starts::records as starts;
use crate::time::UnixTime;

shoal_store::stored_record! {
    pub(crate) DemoKind(StoredDemo) kind demos {
        const REFERENCES: &'static [Reference<StoredDemo>] = &[
            Reference::kind::<RecordedExecutionKind>(
                "execution",
                |demo| Some(Key::new(demo.execution_id.as_str())),
                OnRemove::Cascade,
            ),
            Reference::kind::<shoal_store::space_records::SpaceKind>("space",
                |demo| Some(Key::new(demo.workspace_id.as_str())),
                OnRemove::Cascade,
            ),
        ];
        const UNIQUE: &'static [Index<StoredDemo>] = &[BY_NAME];
        const INDEXES: &'static [Index<StoredDemo>] = &[BY_WORKSPACE];

        fn key(demo: &StoredDemo) -> Key {
            Key::new(demo.execution_id.as_str())
        }

        fn space(demo: &StoredDemo) -> Option<SpaceId> {
            Some(demo.workspace_id.clone())
        }

        fn removal_event(demo: &StoredDemo) -> Option<(SpaceId, SpaceEvent)> {
            let demo_event = demo.has_run.then(|| demo.event())?;
            Some((demo.workspace_id.clone(), SpaceEvent::DemoStopped { demo: demo_event }))
        }
    }
    schema = crate::SCHEMA;
    writer = DemoWriter;
    samples = tests::demos();
}

const BY_NAME: Index<StoredDemo> = Index {
    name: "by_name",
    key: |demo| Some(name_key(&demo.workspace_id, &demo.name)),
};

fn name_key(workspace: &SpaceId, name: &str) -> Key {
    Key::of(&[workspace.as_str(), name])
}

const BY_WORKSPACE: Index<StoredDemo> = Index {
    name: "by_workspace",
    key: |demo| Some(Key::new(demo.workspace_id.as_str())),
};

#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredDemo {
    execution_id: ExecutionId,
    workspace_id: SpaceId,
    name: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    has_run: bool,
    started_at: UnixTime,
    id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    preset: Option<Preset>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    open: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    scheme: Option<Scheme>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    viewer_command: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    environment: BTreeMap<String, String>,
    #[serde(flatten)]
    origin: Origin,
}

impl StoredDemo {
    fn of(
        execution: &ExecutionId,
        workspace: &SpaceId,
        launch: &Launch,
        started_at: UnixTime,
    ) -> Self {
        let Launch {
            id,
            name,
            preset,
            open,
            scheme,
            viewer_command,
            environment,
            origin,
        } = launch.clone();
        Self {
            execution_id: execution.clone(),
            workspace_id: workspace.clone(),
            name,
            has_run: false,
            started_at,
            id,
            preset,
            open,
            scheme,
            viewer_command,
            environment,
            origin,
        }
    }

    fn launch(&self) -> Launch {
        Launch {
            id: self.id.clone(),
            name: self.name.clone(),
            preset: self.preset,
            open: self.open.clone(),
            scheme: self.scheme,
            viewer_command: self.viewer_command.clone(),
            environment: self.environment.clone(),
            origin: self.origin.clone(),
        }
    }

    fn recorded(&self) -> Recorded {
        Recorded {
            workspace_id: self.workspace_id.clone(),
            execution_id: self.execution_id.clone(),
            started_at: self.started_at,
            launch: self.launch(),
            has_run: self.has_run,
        }
    }

    fn event(&self) -> DemoEvent {
        DemoEvent {
            name: self.name.clone(),
            preset: self.preset,
            udid: self.environment.get("SHOAL_SIM_UDID").cloned(),
        }
    }
}

pub fn runs_demo(state: &State, execution: &ExecutionId) -> bool {
    state
        .get::<DemoKind>(&Key::new(execution.as_str()))
        .is_some()
}

fn named<'s>(state: &'s State, workspace: &SpaceId, name: &str) -> Option<&'s StoredDemo> {
    state
        .find::<DemoKind>(&BY_NAME, &name_key(workspace, name))
        .next()
}

/// A start's demo carries the start's name, so the name's demo is the
/// start's only while it carries the start's launch.
pub(crate) fn of_start(state: &State, start: &starts::Start) -> Option<Recorded> {
    named(state, &start.workspace, &start.name)
        .filter(|demo| demo.id == start.launch)
        .map(StoredDemo::recorded)
}

/// Routes a demo's change to the start that launched it, while that start is
/// kept.
pub(crate) struct LaunchedBy;

impl Route for LaunchedBy {
    type Source = DemoKind;
    type Target = starts::StartKind;

    fn affected(before: &State, after: &State, key: &Key) -> Vec<Key> {
        let kept = |launch: &Key| {
            [before, after]
                .iter()
                .any(|state| starts::kept(state, launch))
        };
        let mut launches: Vec<Key> = [before, after]
            .into_iter()
            .filter_map(|state| state.get::<DemoKind>(key))
            .map(|demo| Key::new(demo.id.as_str()))
            .filter(kept)
            .collect();
        launches.dedup();
        launches
    }
}

struct Named;

impl Route for Named {
    type Source = DemoKind;
    type Target = DemoKind;

    fn affected(before: &State, after: &State, key: &Key) -> Vec<Key> {
        let mut names: Vec<Key> = [before, after]
            .into_iter()
            .filter_map(|state| state.get::<DemoKind>(key))
            .map(|demo| name_key(&demo.workspace_id, &demo.name))
            .collect();
        names.dedup();
        names
    }
}

pub(crate) fn name_interest(workspace: &SpaceId, name: &str) -> Interest {
    Interest::one::<Named>(name_key(workspace, name))
}

pub(crate) fn named_launch(state: &State, workspace: &SpaceId, name: &str) -> Option<Launch> {
    named(state, workspace, name).map(StoredDemo::launch)
}

/// Deleting the execution removes this record, so resolve the launch first.
pub fn execution_launch(state: &State, execution: &ExecutionId) -> Option<Launch> {
    (state.get::<DemoKind>(&Key::new(execution.as_str()))).map(StoredDemo::launch)
}

pub(crate) fn unrun_launch(state: &State, execution: &ExecutionId) -> Option<Launch> {
    let demo = state.get::<DemoKind>(&Key::new(execution.as_str()))?;
    (!demo.has_run).then(|| demo.launch())
}

/// Call this in the transaction that registers the execution. A record
/// lasts as long as its execution, so a name still recorded belongs to a
/// demo that runs or is stopping.
pub fn record(
    tx: &Write<'_>,
    execution: &ExecutionId,
    workspace: &SpaceId,
    launch: &Launch,
) -> Result<()> {
    validate_name(&launch.name)?;
    let state = tx.state();
    ensure!(
        named(&state, workspace, &launch.name).is_none(),
        "demo {} is already running; stop it before starting another",
        launch.name
    );
    let claimed = starts::claim(&state, workspace, &launch.name)
        .is_some_and(|start| start.launch != launch.id);
    ensure!(
        !claimed,
        "another start of demo {} took its place",
        launch.name
    );
    let ended = starts::find(&state, &launch.id).is_some_and(|start| !start.claims());
    ensure!(!ended, "the start of demo {} ended already", launch.name);
    let demo = StoredDemo::of(execution, workspace, launch, UnixTime::now());
    tx.put(&DemoWriter::new(), demo);
    Ok(())
}

pub(crate) struct Recorded {
    pub workspace_id: SpaceId,
    pub execution_id: ExecutionId,
    pub started_at: UnixTime,
    pub launch: Launch,
    pub has_run: bool,
}

impl Recorded {
    pub(crate) fn running(self, workspace: SpaceName) -> Running {
        let Self {
            workspace_id,
            execution_id,
            started_at,
            launch,
            has_run,
        } = self;
        Running {
            workspace_id,
            workspace,
            execution_id,
            started_at,
            has_run,
            kind: launch.kind(),
            url: launch.url(),
            viewer: None,
            launch,
            machine: None,
        }
    }
}

pub(crate) fn list(state: &State, workspace: Option<&SpaceId>) -> Vec<Recorded> {
    match workspace {
        Some(workspace) => (state.find::<DemoKind>(&BY_WORKSPACE, &Key::new(workspace.as_str())))
            .map(StoredDemo::recorded)
            .collect(),
        None => state.all::<DemoKind>().map(StoredDemo::recorded).collect(),
    }
}

pub fn mark_run(tx: &Write<'_>, execution: &ExecutionId) -> Result<()> {
    let state = tx.state();
    let Some(demo) = state.get::<DemoKind>(&Key::new(execution.as_str())) else {
        return Ok(());
    };
    if demo.has_run {
        return Ok(());
    }
    let event = SpaceEvent::DemoStarted { demo: demo.event() };
    let workspace = demo.workspace_id.clone();
    let mut ran = StoredDemo::of(execution, &workspace, &demo.launch(), demo.started_at);
    ran.has_run = true;
    tx.put(&DemoWriter::new(), ran);
    shoal_store::journal::append(tx, &workspace, event)
}

#[cfg(test)]
mod tests;
