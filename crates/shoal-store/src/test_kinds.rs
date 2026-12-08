//! Record kinds and tables the store's own tests declare, which exercise
//! every invariant a kind declares and both directions of the boundary.
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::events::SpaceEvent;
use shoal_protocol::state::QueueState;

use crate::boundary::TableReference;
use crate::kinds::{Index, Info, Key, Kind, KindInfo, Lifecycle, OnRemove, Reference, Writer};
use crate::schema::Schema;

/// The schemas a store of the tests' kinds keeps beside core.
pub(crate) static SCHEMAS: crate::Schemas = &[&TEST];

/// The tests' schema: the tables `hosts`, which notes, pins and host
/// operations refer to, and `marks`, `holds` and `tags`, which refer to
/// notes.
pub(crate) static TEST: Schema = Schema {
    name: "test",
    package: "crates/shoal-store",
    version: 1,
    floor: 1,
    migrations: &[],
    rebuilds: &[],
    generated: "CREATE TABLE hosts(id TEXT PRIMARY KEY);
        CREATE TABLE marks(id TEXT PRIMARY KEY, note TEXT NOT NULL);
        CREATE TABLE holds(id TEXT PRIMARY KEY, note TEXT NOT NULL);
        CREATE TABLE tags(id TEXT PRIMARY KEY, note TEXT);",
    kinds: &[NOTES, CHILDREN, GUARDS, PINS, HostOperations::INFO],
    table_references: &[
        TableReference {
            table: "marks",
            column: "note",
            kind: "notes",
            on_remove: OnRemove::Cascade,
        },
        TableReference {
            table: "holds",
            column: "note",
            kind: "notes",
            on_remove: OnRemove::Refuse,
        },
        TableReference {
            table: "tags",
            column: "note",
            kind: "notes",
            on_remove: OnRemove::Clear,
        },
    ],
};

const NOTES: &dyn KindInfo = &Info::<Notes>::NEW;
const CHILDREN: &dyn KindInfo = &Info::<Children>::NEW;
const GUARDS: &dyn KindInfo = &Info::<Guards>::NEW;
const PINS: &dyn KindInfo = &Info::<Pins>::NEW;

/// A note, which a host row may hold, with a unique tag and a lifecycle.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Note {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    pub state: Step,
    pub text: String,
}

/// Where a note's lifecycle stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Step {
    Open,
    Closed,
}

impl Step {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Closed => "closed",
        }
    }
}

impl Note {
    pub fn new(id: &str) -> Self {
        Self {
            id: id.to_owned(),
            host: None,
            tag: None,
            state: Step::Open,
            text: String::new(),
        }
    }
}

pub(crate) enum Notes {}
pub(crate) struct NoteWriter;

impl Writer for NoteWriter {
    type Kind = Notes;
}

pub(crate) const BY_TEXT: Index<Note> = Index {
    name: "by_text",
    key: |note| Some(Key::new(note.text.as_str())),
};

impl Kind for Notes {
    type Record = Note;
    type Writer = NoteWriter;
    const NAME: &'static str = "notes";
    const REFERENCES: &'static [Reference<Note>] = &[Reference::table(
        "host",
        ("hosts", "id"),
        |note| note.host.as_deref().map(Key::from),
        OnRemove::Cascade,
    )];
    const UNIQUE: &'static [Index<Note>] = &[Index {
        name: "by_tag",
        key: |note| note.tag.as_deref().map(Key::from),
    }];
    const INDEXES: &'static [Index<Note>] = &[BY_TEXT];
    const LIFECYCLE: Option<Lifecycle<Note>> = Some(Lifecycle {
        field: "state",
        state: |note| note.state.as_str(),
        moves: &[(Step::Open.as_str(), Step::Closed.as_str())],
    });

    fn info() -> &'static dyn KindInfo {
        NOTES
    }

    fn schema() -> &'static Schema {
        &TEST
    }

    fn key(note: &Note) -> Key {
        Key::new(note.id.as_str())
    }

    /// A note that closes completes the space its text names.
    fn change_event(old: Option<&Note>, new: &Note) -> Option<(SpaceId, SpaceEvent)> {
        let closes = new.state == Step::Closed && old.is_none_or(|old| old.state == Step::Open);
        closes.then(|| (SpaceId::from(new.text.as_str()), SpaceEvent::Completed))
    }
}

/// A record that goes with its note.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Child {
    pub id: String,
    pub note: String,
}

pub(crate) enum Children {}
pub(crate) struct ChildWriter;

impl Writer for ChildWriter {
    type Kind = Children;
}

impl Kind for Children {
    type Record = Child;
    type Writer = ChildWriter;
    const NAME: &'static str = "children";
    const REFERENCES: &'static [Reference<Child>] = &[Reference::kind::<Notes>(
        "note",
        |child| Some(Key::new(child.note.as_str())),
        OnRemove::Cascade,
    )];

    fn info() -> &'static dyn KindInfo {
        CHILDREN
    }

    fn schema() -> &'static Schema {
        &TEST
    }

    fn key(child: &Child) -> Key {
        Key::new(child.id.as_str())
    }
}

/// A record that keeps its note from going.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Guard {
    pub id: String,
    pub note: String,
}

pub(crate) enum Guards {}
pub(crate) struct GuardWriter;

impl Writer for GuardWriter {
    type Kind = Guards;
}

impl Kind for Guards {
    type Record = Guard;
    type Writer = GuardWriter;
    const NAME: &'static str = "guards";
    const REFERENCES: &'static [Reference<Guard>] = &[Reference::kind::<Notes>(
        "note",
        |guard| Some(Key::new(guard.note.as_str())),
        OnRemove::Refuse,
    )];

    fn info() -> &'static dyn KindInfo {
        GUARDS
    }

    fn schema() -> &'static Schema {
        &TEST
    }

    fn key(guard: &Guard) -> Key {
        Key::new(guard.id.as_str())
    }
}

/// A record that stays once its note or its host goes, which clears its
/// reference to it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Pin {
    pub id: String,
    pub note: Option<String>,
    pub host: Option<String>,
}

pub(crate) enum Pins {}
pub(crate) struct PinWriter;

impl Writer for PinWriter {
    type Kind = Pins;
}

impl Kind for Pins {
    type Record = Pin;
    type Writer = PinWriter;
    const NAME: &'static str = "pins";
    const REFERENCES: &'static [Reference<Pin>] = &[
        Reference::kind_cleared::<Notes>(
            "note",
            |pin| pin.note.as_deref().map(Key::from),
            |pin| Pin {
                note: None,
                ..pin.clone()
            },
        ),
        Reference::table_cleared(
            "host",
            ("hosts", "id"),
            |pin| pin.host.as_deref().map(Key::from),
            |pin| Pin {
                host: None,
                ..pin.clone()
            },
        ),
    ];

    fn info() -> &'static dyn KindInfo {
        PINS
    }

    fn schema() -> &'static Schema {
        &TEST
    }

    fn key(pin: &Pin) -> Key {
        Key::new(pin.id.as_str())
    }
}

crate::operations_kind! {
    /// Operations on hosts, of the kinds a queue entry's states name.
    pub(crate) HostOperations(String, QueueState, serde_json::Value) kind host_operations;
    subjects = table("hosts", "id");
    schema = TEST;
    writer = HostOperationWriter;
}

crate::operation_lifecycle! {
    /// The states of a queued host operation.
    pub(crate) QueuedHosts(QueueState) of HostOperations where kind = QueueState::Queued {
        Queued => Starting;
        Starting => Failed;
    }
}
