//! The store's record of each demo start the daemon drives, by its launch.
use std::collections::BTreeMap;

use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::demos::{Preset, Scheme, Unplaced};
use shoal_protocol::sessions::Origin;
use shoal_states::states;
use shoal_store::kinds::{Index, Lifecycle, OnRemove, Reference};
use shoal_store::{Key, State as RecordState, Write};

use super::decide::Effect;
use super::follow_ups::FollowUps;
use crate::time::UnixTime;

shoal_store::stored_record! {
    /// A demo start, by its launch, which goes with its workspace.
    pub(crate) StartKind(StoredStart) kind demo_starts {
        const REFERENCES: &'static [Reference<StoredStart>] = &[Reference::kind::<shoal_store::workspace_records::WorkspaceKind>("workspace",
            |start| Some(Key::new(start.workspace_id.as_str())),
            OnRemove::Cascade,
        )];
        const UNIQUE: &'static [Index<StoredStart>] = &[CLAIMS];
        const INDEXES: &'static [Index<StoredStart>] = &[BY_STEP];
        const LIFECYCLE: Option<Lifecycle<StoredStart>> = Some(Lifecycle {
            field: "state",
            state: |start| start.state.as_str(),
            // One that ran or failed stays so.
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

/// The start that claims a demo's name in a workspace while it places the
/// demo, of which there is one at most.
const CLAIMS: Index<StoredStart> = Index {
    name: "claims",
    key: |start| {
        (start.state == Step::Placing).then(|| claim_key(&start.workspace_id, &start.name))
    },
};

/// The starts in each step.
const BY_STEP: Index<StoredStart> = Index {
    name: "by_step",
    key: |start| Some(Key::new(start.state.as_str())),
};

/// The key [`CLAIMS`] maps the start that claims `name` in `workspace` to.
fn claim_key(workspace: &SpaceId, name: &str) -> Key {
    Key::of(&[workspace.as_str(), name])
}

states!(
    /// How far a demo start got.
    Step {
        /// Its worker places its demo, or placed it and its wrapper has yet
        /// to run the command.
        Placing => "placing",
        /// Its demo ran its command.
        Running => "running",
        /// It failed, as its error says.
        Failed => "failed",
    }
);

/// A demo start as its row keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Start {
    pub launch: String,
    pub workspace: SpaceId,
    pub name: String,
    pub state: State,
    /// When it entered its state.
    pub changed_at: UnixTime,
    pub placed: Placed,
    /// The place a host opened for its demo, once its worker reported it.
    pub place: Option<Origin>,
}

/// A start's state, with what that state keeps.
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

/// What a start places: its demo, the command it runs, the variables of the
/// terminal whose host opens its place, and the space whose coordinator
/// hears that it runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Placed {
    pub demo: Unplaced,
    pub command: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub tells: Option<SpaceId>,
}

/// A start's record: its launch, workspace, name and state, when it
/// entered its state, and what it places.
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

    /// The start this record keeps.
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

/// Record `start`, in the state it begins in, which starts `effect`; a
/// start of the same launch recorded before keeps it from being recorded,
/// and from starting anything.
pub(crate) fn begin(tx: &Write<'_>, start: &Start, effect: Effect) -> Result<FollowUps> {
    if find(&tx.state(), &start.launch).is_some() {
        return Ok(FollowUps::default());
    }
    tx.put(&StartWriter::new(), StoredStart::of(start));
    Ok(FollowUps::apply(start.clone(), effect))
}

/// Move the start of `launch` from `from` to `to` at `now`, which starts
/// `effect`; one another event moved from `from` already stays, and starts
/// nothing.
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

/// Fail the start of `launch` with `error` at `now`, while it is in `from`.
/// A failure starts nothing.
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

/// Move the start of `launch` from `from` to `to` at `now`, returning it as
/// moved; none while another event moved it from `from` already.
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

/// The error a start in `state` keeps.
fn error(state: &State) -> Option<&str> {
    match state {
        State::Failed(error) => Some(error),
        State::Placing | State::Running => None,
    }
}

/// Record `place` as where the demo of the start of `launch`, while it
/// places it, runs.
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

/// The start of `launch`.
pub(crate) fn find(state: &RecordState, launch: &str) -> Option<Start> {
    (state.get::<StartKind>(&Key::new(launch))).map(StoredStart::start)
}

/// The starts that claim their demo's name, which the driver moves on.
pub(crate) fn claiming(state: &RecordState) -> Vec<Start> {
    (state.find::<StartKind>(&BY_STEP, &Key::new(Step::Placing.as_str())))
        .map(StoredStart::start)
        .collect()
}

/// The start that claims the demo `name` of `workspace`.
pub(crate) fn claim(state: &RecordState, workspace: &SpaceId, name: &str) -> Option<Start> {
    (state.find::<StartKind>(&CLAIMS, &claim_key(workspace, name)))
        .map(StoredStart::start)
        .next()
}

/// Forget the starts that ran or failed before `before`.
pub(crate) fn forget_ended(tx: &Write<'_>, before: UnixTime) {
    let state = tx.state();
    let ended = [Step::Running, Step::Failed].into_iter().flat_map(|step| {
        (state.find::<StartKind>(&BY_STEP, &Key::new(step.as_str())))
            .filter(|start| start.changed_at < before)
            .map(|start| Key::new(start.launch_id.as_str()))
    });
    for launch in ended.collect::<Vec<_>>() {
        tx.remove(&StartWriter::new(), &launch);
    }
}

impl Start {
    /// Whether it still claims its demo's name: it places the demo.
    pub(crate) fn claims(&self) -> bool {
        self.state == State::Placing
    }
}

#[cfg(test)]
mod tests;
