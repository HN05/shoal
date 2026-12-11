//! What each trigger passes of the row it saw, keyed by that row's own
//! column names, and the event Rust builds from it.
use crate::workspace_records::StoredCheckout;
use std::collections::BTreeMap;

use anyhow::{Context, Result, bail};
use rusqlite::Connection;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::events::{
    AgentStateEvent, DemoEvent, EventKind, HandoffEvent, ReviewEvent, SimulatorEvent, SpaceEvent,
};
use shoal_protocol::transcripts::HandedOverSession;

use crate::workspace_records::StoredWorkspace;

/// An event a trigger records, with its error.
pub(super) struct Triggered {
    pub(super) event: SpaceEvent,
    pub(super) error: Option<String>,
}

impl From<SpaceEvent> for Triggered {
    fn from(event: SpaceEvent) -> Self {
        Self { event, error: None }
    }
}

/// The event of `kind` that the trigger of the space `id` records from
/// `source`; none when what it names is gone.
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
        EventKind::ReviewReady | EventKind::ReviewCleared => built::<Review>,
        EventKind::AgentState => built::<State>,
        // The demo triggers that core's migrations make until 442 drops
        // them; the demos' records journal these events themselves.
        EventKind::DemoStarted | EventKind::DemoStopped => built::<Demo>,
        // The simulator triggers that core's migrations make until 457
        // drops them; the simulators' records journal these events
        // themselves.
        EventKind::SimulatorAcquired | EventKind::SimulatorReleased => built::<Simulator>,
        // The handoff trigger that core's migrations make until 461 drops
        // it; the handoffs' records journal the event themselves.
        EventKind::Converted => built::<Conversion>,
        other => bail!("no trigger records {other}"),
    };
    build(db, kind, id, source)
}

/// A trigger's source row, which builds the event of `kind` it records for
/// the space `id`; none when what it names is gone.
trait Source: DeserializeOwned {
    fn event(self, db: &Connection, kind: EventKind, id: &SpaceId) -> Result<Option<Triggered>>;
}

/// The event `source`, read as the row type `T`, records.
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

/// The refusal of `kind` from a source type that records other kinds.
fn unexpected(kind: EventKind) -> Result<Option<Triggered>> {
    bail!("no trigger source of this shape records {kind}")
}

fn recorded(event: SpaceEvent) -> Result<Option<Triggered>> {
    Ok(Some(event.into()))
}

/// The creation of the space `id`, which names its base and parent as
/// they are recorded now.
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

/// A source with no columns, for a kind that records nothing of its own.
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

/// A space that became ready: a new one, without the workspace's record,
/// or a workspace whose move to ready recorded no error, which its record
/// shows.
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

/// A workspace whose setup failed, with the error its record keeps.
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

/// A ready mark as its row holds it, by the same names its event gives.
#[derive(Deserialize)]
#[serde(transparent)]
struct Review(ReviewEvent);

impl Source for Review {
    fn event(self, _: &Connection, kind: EventKind, _: &SpaceId) -> Result<Option<Triggered>> {
        let mut review = self.0;
        // An empty URL marks the space itself.
        review.url = review.url.filter(|url| !url.is_empty());
        recorded(match kind {
            EventKind::ReviewReady => SpaceEvent::ReviewReady { review },
            EventKind::ReviewCleared => SpaceEvent::ReviewCleared { review },
            other => return unexpected(other),
        })
    }
}

/// The agent's turn state now, by the name its event gives it; none once
/// its execution ended.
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Demo {
    name: String,
    record: DemoRecord,
}

/// What a demo's record says of its preset and the simulator it runs on.
#[derive(Deserialize)]
struct DemoRecord {
    #[serde(default)]
    preset: Option<shoal_protocol::demos::Preset>,
    #[serde(default)]
    environment: BTreeMap<String, String>,
}

impl Source for Demo {
    fn event(mut self, _: &Connection, kind: EventKind, _: &SpaceId) -> Result<Option<Triggered>> {
        let demo = DemoEvent {
            udid: self.record.environment.remove("SHOAL_SIM_UDID"),
            name: self.name,
            preset: self.record.preset,
        };
        recorded(match kind {
            EventKind::DemoStarted => SpaceEvent::DemoStarted { demo },
            EventKind::DemoStopped => SpaceEvent::DemoStopped { demo },
            other => return unexpected(other),
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Simulator {
    record: SimulatorRecord,
}

/// What a simulator's record says of its lease and device.
#[derive(Deserialize)]
struct SimulatorRecord {
    lease_name: Option<String>,
    udid: Option<String>,
    device: String,
    runtime: String,
}

impl Source for Simulator {
    fn event(self, _: &Connection, kind: EventKind, _: &SpaceId) -> Result<Option<Triggered>> {
        let simulator = Box::new(SimulatorEvent {
            name: self.record.lease_name.unwrap_or_default(),
            udid: self.record.udid,
            device: self.record.device,
            runtime: self.record.runtime,
        });
        recorded(match kind {
            EventKind::SimulatorAcquired => SpaceEvent::SimulatorAcquired { simulator },
            EventKind::SimulatorReleased => SpaceEvent::SimulatorReleased { simulator },
            other => return unexpected(other),
        })
    }
}

/// A conversion of the space's kind, without columns, or a handoff to
/// another agent tool as its row holds it once the new session started.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Conversion {
    #[serde(default)]
    record: Option<HandoffRecord>,
    #[serde(default)]
    session: Option<shoal_ids::agent_session_ids::AgentSessionId>,
}

#[derive(Deserialize)]
struct HandoffRecord {
    from: HandedOverSession,
    to: HandedOverSession,
}

impl Source for Conversion {
    fn event(self, _: &Connection, _: EventKind, _: &SpaceId) -> Result<Option<Triggered>> {
        let handoff = self.handoff().map(Box::new);
        recorded(SpaceEvent::Converted { handoff })
    }
}

impl Conversion {
    fn handoff(self) -> Option<HandoffEvent> {
        let record = self.record?;
        let mut to = record.to;
        to.session = self.session;
        Some(HandoffEvent {
            from: record.from,
            to,
        })
    }
}
