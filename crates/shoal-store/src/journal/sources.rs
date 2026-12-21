use crate::workspace_records::StoredCheckout;

use anyhow::{Context, Result, bail};
use rusqlite::Connection;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::events::{AgentStateEvent, EventKind, SpaceEvent};

use crate::workspace_records::StoredWorkspace;

pub(super) struct Triggered {
    pub(super) event: SpaceEvent,
    pub(super) error: Option<String>,
}

impl From<SpaceEvent> for Triggered {
    fn from(event: SpaceEvent) -> Self {
        Self { event, error: None }
    }
}

/// None when what it names is gone.
pub(super) fn event(
    db: &Connection,
    kind: EventKind,
    id: &SpaceId,
    source: &str,
) -> Result<Option<Triggered>> {
    let build = match kind {
        EventKind::Undone => built::<Empty>,
        // The workspace triggers that core's migrations make until 475
        // drops them; the workspaces' writers journal these events
        // themselves.
        EventKind::Renamed => built::<Empty>,
        EventKind::Ready => built::<Ready>,
        EventKind::SetupFailed => built::<Failed>,
        EventKind::AgentState => built::<State>,
        other => bail!("no trigger records {other}"),
    };
    build(db, kind, id, source)
}

/// None when what it names is gone.
trait Source: DeserializeOwned {
    fn event(self, db: &Connection, kind: EventKind, id: &SpaceId) -> Result<Option<Triggered>>;
}

fn built<T: Source>(
    db: &Connection,
    kind: EventKind,
    id: &SpaceId,
    source: &str,
) -> Result<Option<Triggered>> {
    let row: T =
        serde_json::from_str(source).with_context(|| format!("invalid trigger source {source}"))?;
    row.event(db, kind, id)
}

fn unexpected(kind: EventKind) -> Result<Option<Triggered>> {
    bail!("no trigger source of this shape records {kind}")
}

fn recorded(event: SpaceEvent) -> Result<Option<Triggered>> {
    Ok(Some(event.into()))
}

/// Names its base and parent as they are recorded now.
pub(super) fn created(state: &crate::State, id: &SpaceId) -> SpaceEvent {
    let workspace = crate::spaces::workspace_row(state, id);
    let base = workspace.and_then(|workspace| match &workspace.checkout {
        StoredCheckout::Pending { base, .. } => base.as_ref(),
        StoredCheckout::Created { base, .. } => Some(base),
    });
    SpaceEvent::Created {
        base_ref: base.and_then(|base| base.reference.clone()),
        base_workspace: super::base_of(state, id),
        parent: crate::parent_records::named_parent(state, id),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Empty {}

impl Source for Empty {
    fn event(self, _: &Connection, kind: EventKind, _: &SpaceId) -> Result<Option<Triggered>> {
        recorded(match kind {
            EventKind::Undone => SpaceEvent::Undone,
            EventKind::Renamed => SpaceEvent::Renamed,
            other => return unexpected(other),
        })
    }
}

/// A new space, without the workspace's record, or a workspace whose move to
/// ready recorded no error, which its record shows.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Ready {
    #[serde(default)]
    record: Option<StoredWorkspace>,
}

impl Source for Ready {
    fn event(self, _: &Connection, _: EventKind, _: &SpaceId) -> Result<Option<Triggered>> {
        if (self.record).is_some_and(|record| record.error.is_some()) {
            return Ok(None);
        }
        recorded(SpaceEvent::Ready)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Failed {
    record: StoredWorkspace,
}

impl Source for Failed {
    fn event(self, _: &Connection, _: EventKind, _: &SpaceId) -> Result<Option<Triggered>> {
        Ok(Some(Triggered {
            error: self.record.error,
            ..SpaceEvent::SetupFailed.into()
        }))
    }
}

/// None once its execution ended.
#[derive(Deserialize)]
#[serde(transparent)]
struct State(AgentStateEvent);

impl Source for State {
    fn event(self, _: &Connection, _: EventKind, _: &SpaceId) -> Result<Option<Triggered>> {
        recorded(SpaceEvent::AgentState {
            agent_state: self.0,
        })
    }
}
