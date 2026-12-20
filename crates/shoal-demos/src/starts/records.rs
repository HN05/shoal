use std::collections::BTreeMap;

use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::demos::{Preset, Scheme, Unplaced};
use shoal_protocol::sessions::Origin;
use shoal_states::states;
use shoal_store::kinds::{Index, Lifecycle, OnRemove, Reference};
use shoal_store::watches::Interest;
use shoal_store::{Key, State as RecordState, Write};

use super::decide::Effect;
use super::follow_ups::FollowUps;
use crate::time::UnixTime;

shoal_store::stored_record! {
    pub(crate) StartKind(StoredStart) kind demo_starts {
        const REFERENCES: &'static [Reference<StoredStart>] = &[Reference::kind::<shoal_store::space_records::SpaceKind>("space",
            |start| Some(Key::new(start.workspace_id.as_str())),
            OnRemove::Cascade,
        )];
        const UNIQUE: &'static [Index<StoredStart>] = &[CLAIMS];
        const INDEXES: &'static [Index<StoredStart>] = &[BY_STEP];
        const LIFECYCLE: Option<Lifecycle<StoredStart>> = Some(Lifecycle {
            field: "state",
            state: |start| start.state.as_str(),
            moves: &[
                (Step::Placing.as_str(), Step::Running.as_str()),
                (Step::Placing.as_str(), Step::Failed.as_str()),
            ],
        });

        fn key(start: &StoredStart) -> Key {
            Key::new(start.launch_id.as_str())
        }

        fn space(start: &StoredStart) -> Option<SpaceId> {
            Some(start.workspace_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = StartWriter;
    samples = tests::starts();
}

const CLAIMS: Index<StoredStart> = Index {
    name: "claims",
    key: |start| {
        (start.state == Step::Placing).then(|| claim_key(&start.workspace_id, &start.name))
    },
};

const BY_STEP: Index<StoredStart> = Index {
    name: "by_step",
    key: |start| Some(Key::new(start.state.as_str())),
};

fn claim_key(workspace: &SpaceId, name: &str) -> Key {
    Key::of(&[workspace.as_str(), name])
}

states!(
    Step {
        Placing => "placing",
        Running => "running",
        Failed => "failed",
    }
);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Start {
    pub launch: String,
    pub workspace: SpaceId,
    pub name: String,
    pub state: State,
    pub changed_at: UnixTime,
    pub placed: Placed,
    pub place: Option<Origin>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum State {
    Placing,
    Running,
    Failed(String),
}

impl State {
    pub(crate) fn step(&self) -> Step {
        match self {
            Self::Placing => Step::Placing,
            Self::Running => Step::Running,
            Self::Failed(_) => Step::Failed,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Placed {
    pub demo: Unplaced,
    pub command: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub tells: Option<SpaceId>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredStart {
    launch_id: String,
    workspace_id: SpaceId,
    name: String,
    state: Step,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    changed_at: UnixTime,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    place: Option<Origin>,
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
    command: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    env: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tells: Option<SpaceId>,
}

impl StoredStart {
    fn of(start: &Start) -> Self {
        let placed = &start.placed;
        let Unplaced {
            id: _,
            name: _,
            preset,
            open,
            scheme,
            viewer_command,
            environment,
        } = placed.demo.clone();
        Self {
            launch_id: start.launch.clone(),
            workspace_id: start.workspace.clone(),
            name: start.name.clone(),
            state: start.state.step(),
            error: error(&start.state).map(str::to_owned),
            changed_at: start.changed_at,
            place: start.place.clone(),
            preset,
            open,
            scheme,
            viewer_command,
            environment,
            command: placed.command.clone(),
            env: placed.env.clone(),
            tells: placed.tells.clone(),
        }
    }

    fn start(&self) -> Start {
        let state = match (self.state, &self.error) {
            (Step::Placing, _) => State::Placing,
            (Step::Running, _) => State::Running,
            (Step::Failed, error) => State::Failed(error.clone().unwrap_or_default()),
        };
        Start {
            launch: self.launch_id.clone(),
            workspace: self.workspace_id.clone(),
            name: self.name.clone(),
            state,
            changed_at: self.changed_at,
            placed: Placed {
                demo: Unplaced {
                    id: self.launch_id.clone(),
                    name: self.name.clone(),
                    preset: self.preset,
                    open: self.open.clone(),
                    scheme: self.scheme,
                    viewer_command: self.viewer_command.clone(),
                    environment: self.environment.clone(),
                },
                command: self.command.clone(),
                env: self.env.clone(),
                tells: self.tells.clone(),
            },
            place: self.place.clone(),
        }
    }
}

pub(crate) fn begin(tx: &Write<'_>, start: &Start, effect: Effect) -> Result<FollowUps> {
    if find(&tx.state(), &start.launch).is_some() {
        return Ok(FollowUps::default());
    }
    tx.put(&StartWriter::new(), StoredStart::of(start));
    Ok(FollowUps::apply(start.clone(), effect))
}

pub(crate) fn transition(
    tx: &Write<'_>,
    launch: &str,
    from: Step,
    to: &State,
    effect: Option<Effect>,
    now: UnixTime,
) -> Result<FollowUps> {
    let Some(moved) = move_to(tx, launch, from, to, now) else {
        return Ok(FollowUps::default());
    };
    Ok(match effect {
        Some(effect) => FollowUps::apply(moved, effect),
        None => FollowUps::default(),
    })
}

pub(crate) fn fail(
    tx: &Write<'_>,
    launch: &str,
    from: Step,
    error: String,
    now: UnixTime,
) -> Result<()> {
    move_to(tx, launch, from, &State::Failed(error), now);
    Ok(())
}

fn move_to(tx: &Write<'_>, launch: &str, from: Step, to: &State, now: UnixTime) -> Option<Start> {
    let start = find(&tx.state(), launch)?;
    if start.state.step() != from {
        return None;
    }
    let moved = Start {
        state: to.clone(),
        changed_at: now,
        ..start
    };
    tx.put(&StartWriter::new(), StoredStart::of(&moved));
    Some(moved)
}

fn error(state: &State) -> Option<&str> {
    match state {
        State::Failed(error) => Some(error),
        State::Placing | State::Running => None,
    }
}

pub(crate) fn placed_in(tx: &Write<'_>, launch: &str, place: Origin) -> Result<()> {
    let Some(start) = find(&tx.state(), launch) else {
        return Ok(());
    };
    if start.state != State::Placing {
        return Ok(());
    }
    let placed = Start {
        place: Some(place),
        ..start
    };
    tx.put(&StartWriter::new(), StoredStart::of(&placed));
    Ok(())
}

pub(crate) fn find(state: &RecordState, launch: &str) -> Option<Start> {
    (state.get::<StartKind>(&Key::new(launch))).map(StoredStart::start)
}

pub(crate) fn claiming(state: &RecordState) -> Vec<Start> {
    (state.find::<StartKind>(&BY_STEP, &Key::new(Step::Placing.as_str())))
        .map(StoredStart::start)
        .collect()
}

pub(crate) fn claim(state: &RecordState, workspace: &SpaceId, name: &str) -> Option<Start> {
    (state.find::<StartKind>(&CLAIMS, &claim_key(workspace, name)))
        .map(StoredStart::start)
        .next()
}

pub(crate) fn launches(state: &RecordState) -> Vec<String> {
    (state.all::<StartKind>())
        .map(|start| start.launch_id.clone())
        .collect()
}

pub(crate) fn kept(state: &RecordState, launch: &Key) -> bool {
    state.get::<StartKind>(launch).is_some()
}

pub(crate) fn forget(tx: &Write<'_>, launch: &str) {
    tx.remove(&StartWriter::new(), &Key::new(launch));
}

pub(crate) fn interest(launch: &str) -> Interest {
    Interest::one::<StartKind>(Key::new(launch))
}

pub(crate) fn driver_interests() -> [Interest; 2] {
    [
        Interest::all::<StartKind>(),
        Interest::all::<crate::records::LaunchedBy>(),
    ]
}

impl Start {
    pub(crate) fn claims(&self) -> bool {
        self.state == State::Placing
    }
}

#[cfg(test)]
mod tests;
