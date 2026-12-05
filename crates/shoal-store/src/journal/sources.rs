//! What each trigger passes of the row it saw, keyed by that row's own
//! column names, and the event Rust builds from it.
use std::collections::BTreeMap;

use anyhow::{Context, Result, bail};
use rusqlite::{Connection, OptionalExtension};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::events::{
    AgentStateEvent, DemoEvent, EventKind, HandoffEvent, ReviewEvent, SimulatorEvent, SpaceEvent,
};
use shoal_protocol::model::SpaceRef;
use shoal_protocol::transcripts::HandedOverSession;

use crate::parent_records::StoredParent;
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
        EventKind::Created => built::<Created>,
        EventKind::Undone | EventKind::Renamed => built::<Empty>,
        EventKind::Ready => built::<Ready>,
        EventKind::SetupFailed => built::<Failed>,
        EventKind::ParentChanged => built::<Parent>,
        EventKind::ChildCreated | EventKind::ChildRemoved => built::<Child>,
        EventKind::ReviewReady | EventKind::ReviewCleared => built::<Review>,
        EventKind::AgentState => built::<State>,
        // The demo triggers that core's migrations make until 442 drops
        // them; the demos' records journal these events themselves.
        EventKind::DemoStarted | EventKind::DemoStopped => built::<Demo>,
        EventKind::SimulatorAcquired | EventKind::SimulatorReleased => built::<Simulator>,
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

/// The space `id` as an event names another space.
fn space_ref(db: &Connection, id: &SpaceId) -> Result<Option<SpaceRef>> {
    Ok(db
        .query_row(
            &format!(
                "SELECT {} FROM spaces LEFT JOIN workspaces USING(id) WHERE spaces.id=?1",
                crate::tree::SPACE_REF_COLUMNS
            ),
            [id],
            crate::tree::space_ref,
        )
        .optional()?)
}

/// The parent `id` that a space's `link` names: the space here, else the
/// one another joined machine runs, as the link keeps it.
fn parent_ref(db: &Connection, id: SpaceId, link: StoredParent) -> Result<Option<SpaceRef>> {
    Ok(match space_ref(db, &id)? {
        Some(here) => Some(here),
        None => (link.elsewhere).map(|listed| listed.space_ref(id)),
    })
}

/// The parent of the space `id`, as an event names it; none for a space
/// below space 0.
pub(super) fn parent(db: &Connection, id: &SpaceId) -> Result<Option<SpaceRef>> {
    match crate::parent_records::link(db, id)? {
        Some((parent, link)) => parent_ref(db, parent, link),
        None => Ok(None),
    }
}

/// A space's creation, which reads its base and parent as they are
/// recorded now.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Created {}

impl Source for Created {
    fn event(self, db: &Connection, _: EventKind, id: &SpaceId) -> Result<Option<Triggered>> {
        let base_ref: Option<String> = db
            .query_row("SELECT base_ref FROM workspaces WHERE id=?1", [id], |row| {
                row.get(0)
            })
            .optional()?
            .flatten();
        recorded(SpaceEvent::Created {
            base_ref,
            base_workspace: super::base_of(db, id)?,
            parent: parent(db, id)?,
        })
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

/// The parent the space has now; none once it is top-level, below space 0.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Parent {
    parent_id: Option<SpaceId>,
}

impl Source for Parent {
    fn event(self, db: &Connection, _: EventKind, id: &SpaceId) -> Result<Option<Triggered>> {
        let parent = match crate::parent_records::link(db, id)? {
            Some((parent, link)) if self.parent_id.as_ref() == Some(&parent) => {
                parent_ref(db, parent, link)?
            }
            _ => None,
        };
        recorded(SpaceEvent::ParentChanged { parent })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Child {
    id: SpaceId,
}

impl Source for Child {
    fn event(self, db: &Connection, kind: EventKind, _: &SpaceId) -> Result<Option<Triggered>> {
        let Some(child) = space_ref(db, &self.id)? else {
            return Ok(None);
        };
        recorded(match kind {
            EventKind::ChildCreated => SpaceEvent::ChildCreated { child },
            EventKind::ChildRemoved => SpaceEvent::ChildRemoved { child },
            other => return unexpected(other),
        })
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
