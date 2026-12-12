//! Record kinds: the records the store holds in memory, each kind declared
//! once with [`stored_record!`](crate::stored_record) with its key, its
//! space, its references, its indexes and its lifecycle.
//! `docs/design/daemon.md`, under Live state, says how the store keeps and
//! checks them.
use std::{any::Any, fmt, marker::PhantomData, sync::Arc};

use anyhow::{Context, Result};
use serde::{Serialize, de::DeserializeOwned};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::events::SpaceEvent;
use shoal_protocol::subscriptions::changes::Affected;

use crate::schema::Schema;
use crate::state::State;

/// A record as live state holds it, whatever its kind.
#[doc(hidden)]
pub type Stored = Arc<dyn Any + Send + Sync>;

/// What names one record of a kind, and what an index maps a record to.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Key(String);

impl Key {
    pub fn new(text: impl Into<String>) -> Self {
        Self(text.into())
    }

    /// A key of several parts, as the JSON array of them, so that no part
    /// can run into the next.
    pub fn of(parts: &[&str]) -> Self {
        Self(serde_json::to_string(parts).expect("strings serialize"))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.0, f)
    }
}

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<&str> for Key {
    fn from(text: &str) -> Self {
        Self::new(text)
    }
}

/// What removing a record does to a record that refers to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnRemove {
    /// The removal fails while the referring record remains.
    Refuse,
    /// The referring record goes too.
    Cascade,
    /// The referring record stays with the reference cleared, as SQL's
    /// `ON DELETE SET NULL` leaves a row.
    Clear,
}

/// What a reference names: a record of a kind, or a row of a table that
/// has not moved into the store's records.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Kind(&'static str),
    Table {
        table: &'static str,
        column: &'static str,
    },
}

impl fmt::Display for Target {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Kind(kind) => write!(f, "{kind}"),
            Self::Table { table, column } => write!(f, "{table}.{column}"),
        }
    }
}

/// A field of a record of kind `R` that names another record.
pub struct Reference<R> {
    pub name: &'static str,
    pub target: Target,
    pub removal: Removal<R>,
    /// The key of the record it names, none when it names none.
    pub key: fn(&R) -> Option<Key>,
}

/// What removing the record a reference names does to a record `R` that
/// refers to it, as [`OnRemove`] names it, with how a reference that
/// clears is cleared.
pub enum Removal<R> {
    Refuse,
    Cascade,
    /// The referring record as this makes it, with the reference cleared.
    Clear(fn(&R) -> R),
}

impl<R> Removal<R> {
    /// What the removal does.
    pub const fn on_remove(&self) -> OnRemove {
        match self {
            Self::Refuse => OnRemove::Refuse,
            Self::Cascade => OnRemove::Cascade,
            Self::Clear(_) => OnRemove::Clear,
        }
    }
}

impl<R> Reference<R> {
    /// A reference to a record of the kind `K`, whose removal refuses or
    /// cascades as `on_remove` says.
    pub const fn kind<K: Kind>(
        name: &'static str,
        key: fn(&R) -> Option<Key>,
        on_remove: OnRemove,
    ) -> Self {
        Self::new(name, Target::Kind(K::NAME), key, on_remove)
    }

    /// A reference to the row of `table` whose `column` holds the key,
    /// whose deletion refuses or cascades as `on_remove` says.
    pub const fn table(
        name: &'static str,
        (table, column): (&'static str, &'static str),
        key: fn(&R) -> Option<Key>,
        on_remove: OnRemove,
    ) -> Self {
        Self::new(name, Target::Table { table, column }, key, on_remove)
    }

    /// A reference to a record of the kind `K`, which its removal clears
    /// as `clear` does.
    pub const fn kind_cleared<K: Kind>(
        name: &'static str,
        key: fn(&R) -> Option<Key>,
        clear: fn(&R) -> R,
    ) -> Self {
        Self::clearing(name, Target::Kind(K::NAME), key, clear)
    }

    /// A reference to the row of `table` whose `column` holds the key,
    /// which the row's deletion clears as `clear` does.
    pub const fn table_cleared(
        name: &'static str,
        (table, column): (&'static str, &'static str),
        key: fn(&R) -> Option<Key>,
        clear: fn(&R) -> R,
    ) -> Self {
        Self::clearing(name, Target::Table { table, column }, key, clear)
    }

    const fn new(
        name: &'static str,
        target: Target,
        key: fn(&R) -> Option<Key>,
        on_remove: OnRemove,
    ) -> Self {
        let removal = match on_remove {
            OnRemove::Refuse => Removal::Refuse,
            OnRemove::Cascade => Removal::Cascade,
            OnRemove::Clear => panic!("a reference that clears names how, as a cleared reference"),
        };
        Self {
            name,
            target,
            removal,
            key,
        }
    }

    const fn clearing(
        name: &'static str,
        target: Target,
        key: fn(&R) -> Option<Key>,
        clear: fn(&R) -> R,
    ) -> Self {
        Self {
            name,
            target,
            removal: Removal::Clear(clear),
            key,
        }
    }
}

/// An index of the records of kind `R`, by the key it maps each to; a
/// record it maps to none stays out of it.
pub struct Index<R> {
    pub name: &'static str,
    pub key: fn(&R) -> Option<Key>,
}

/// The lifecycle field of the records of kind `R`, with each move it may
/// make, from the first state to the second. A record may always keep its
/// state.
pub struct Lifecycle<R> {
    pub field: &'static str,
    pub state: fn(&R) -> &'static str,
    pub moves: &'static [(&'static str, &'static str)],
}

/// A kind of record the store holds, which
/// [`stored_record!`](crate::stored_record) declares.
pub trait Kind: Sized + 'static {
    /// The type of its records, encoded as MessagePack with named fields.
    type Record: Serialize + DeserializeOwned + Send + Sync + 'static;
    /// The handle that writes its records, which only the owner crate
    /// makes.
    type Writer: Writer<Kind = Self>;
    /// The name the change log and the snapshots give the kind.
    const NAME: &'static str;
    /// The references of its records to other records.
    const REFERENCES: &'static [Reference<Self::Record>] = &[];
    /// The indexes that map at most one record to each key.
    const UNIQUE: &'static [Index<Self::Record>] = &[];
    /// The indexes its queries read.
    const INDEXES: &'static [Index<Self::Record>] = &[];
    const LIFECYCLE: Option<Lifecycle<Self::Record>> = None;

    /// The kind as the store handles every kind.
    fn info() -> &'static dyn KindInfo;

    /// The schema whose migrations bring the kind's records to this build.
    fn schema() -> &'static Schema;

    fn key(record: &Self::Record) -> Key;

    /// The space the record belongs to.
    fn space(_record: &Self::Record) -> Option<SpaceId> {
        None
    }

    /// The records every store holds from its start, before the log's
    /// first entry, such as the built-in spaces.
    fn built_in() -> Vec<Self::Record> {
        Vec::new()
    }

    /// What a put or a removal of the record affects among the protocol
    /// records, read from `state` as the change leaves it or as it was
    /// before: the records of the space the record belongs to, unless the
    /// kind says otherwise.
    fn affects(_state: &State, record: &Self::Record) -> Vec<Affected> {
        Self::space(record)
            .map(Affected::Space)
            .into_iter()
            .collect()
    }

    /// The event the journal records of the record's removal, whether a
    /// writer or a cascade removes it.
    fn removal_event(_record: &Self::Record) -> Option<(SpaceId, SpaceEvent)> {
        None
    }

    /// The event the journal records of a write that puts `new` where the
    /// write began with `old`, none before the record's first put.
    fn change_event(
        _old: Option<&Self::Record>,
        _new: &Self::Record,
    ) -> Option<(SpaceId, SpaceEvent)> {
        None
    }
}

/// The handle that writes the records of a kind. Its owner crate alone
/// makes one, so the compiler keeps other crates from writing them.
pub trait Writer: 'static {
    type Kind: Kind;
}

/// The keys of one record in each index of its kind, in the order its
/// kind declares them.
#[doc(hidden)]
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Keys {
    pub unique: Vec<Option<Key>>,
    pub indexes: Vec<Option<Key>>,
    pub references: Vec<Option<Key>>,
}

/// A reference of a kind, as the store checks it.
#[doc(hidden)]
#[derive(Debug, Clone, Copy)]
pub struct Referring {
    pub name: &'static str,
    pub target: Target,
    pub on_remove: OnRemove,
}

/// A kind as the store handles every kind, over records it holds without
/// their type.
pub trait KindInfo: Send + Sync + 'static {
    fn name(&self) -> &'static str;

    fn schema(&self) -> &'static Schema;

    /// The names of its unique indexes, then of its other indexes.
    fn index_names(&self) -> (Vec<&'static str>, Vec<&'static str>);

    /// Its references, in the order [`Keys::references`] keeps.
    #[doc(hidden)]
    fn referring(&self) -> Vec<Referring>;

    /// Its lifecycle field and the moves it may make.
    fn moves(&self) -> Option<(&'static str, &'static [(&'static str, &'static str)])>;

    #[doc(hidden)]
    fn decode(&self, body: &[u8]) -> Result<Stored>;

    #[doc(hidden)]
    fn encode(&self, record: &Stored) -> Result<Vec<u8>>;

    #[doc(hidden)]
    fn json(&self, record: &Stored) -> Result<serde_json::Value>;

    #[doc(hidden)]
    fn key(&self, record: &Stored) -> Key;

    #[doc(hidden)]
    fn space(&self, record: &Stored) -> Option<SpaceId>;

    #[doc(hidden)]
    fn keys(&self, record: &Stored) -> Keys;

    /// `record` with its reference `at`, one that clears, cleared.
    #[doc(hidden)]
    fn cleared(&self, record: &Stored, at: usize) -> Stored;

    #[doc(hidden)]
    fn state(&self, record: &Stored) -> Option<&'static str>;

    #[doc(hidden)]
    fn built_in(&self) -> Vec<Stored>;

    #[doc(hidden)]
    fn affects(&self, state: &State, record: &Stored) -> Vec<Affected>;

    #[doc(hidden)]
    fn removal_event(&self, record: &Stored) -> Option<(SpaceId, SpaceEvent)>;

    #[doc(hidden)]
    fn change_event(&self, old: Option<&Stored>, new: &Stored) -> Option<(SpaceId, SpaceEvent)>;
}

/// The kind `K` as [`KindInfo`], which
/// [`stored_record!`](crate::stored_record) gives it.
pub struct Info<K>(PhantomData<fn() -> K>);

impl<K> Info<K> {
    pub const NEW: Self = Self(PhantomData);
}

/// The record of kind `K` that `record` holds.
pub(crate) fn typed<K: Kind>(record: &Stored) -> &K::Record {
    (record.downcast_ref::<K::Record>()).expect("live state holds each record as its kind's type")
}

fn index_keys<R>(indexes: &[Index<R>], record: &R) -> Vec<Option<Key>> {
    indexes.iter().map(|index| (index.key)(record)).collect()
}

impl<K: Kind> KindInfo for Info<K> {
    fn name(&self) -> &'static str {
        K::NAME
    }

    fn schema(&self) -> &'static Schema {
        K::schema()
    }

    fn index_names(&self) -> (Vec<&'static str>, Vec<&'static str>) {
        let names = |indexes: &[Index<K::Record>]| indexes.iter().map(|i| i.name).collect();
        (names(K::UNIQUE), names(K::INDEXES))
    }

    fn referring(&self) -> Vec<Referring> {
        (K::REFERENCES.iter())
            .map(|reference| Referring {
                name: reference.name,
                target: reference.target,
                on_remove: reference.removal.on_remove(),
            })
            .collect()
    }

    fn moves(&self) -> Option<(&'static str, &'static [(&'static str, &'static str)])> {
        K::LIFECYCLE.map(|lifecycle| (lifecycle.field, lifecycle.moves))
    }

    fn decode(&self, body: &[u8]) -> Result<Stored> {
        let record: K::Record = (rmp_serde::from_slice(body))
            .with_context(|| format!("decode a record of kind {}", K::NAME))?;
        Ok(Arc::new(record))
    }

    fn encode(&self, record: &Stored) -> Result<Vec<u8>> {
        (rmp_serde::to_vec_named(typed::<K>(record)))
            .with_context(|| format!("encode a record of kind {}", K::NAME))
    }

    fn json(&self, record: &Stored) -> Result<serde_json::Value> {
        Ok(serde_json::to_value(typed::<K>(record))?)
    }

    fn key(&self, record: &Stored) -> Key {
        K::key(typed::<K>(record))
    }

    fn space(&self, record: &Stored) -> Option<SpaceId> {
        K::space(typed::<K>(record))
    }

    fn keys(&self, record: &Stored) -> Keys {
        let record = typed::<K>(record);
        Keys {
            unique: index_keys(K::UNIQUE, record),
            indexes: index_keys(K::INDEXES, record),
            references: (K::REFERENCES.iter())
                .map(|reference| (reference.key)(record))
                .collect(),
        }
    }

    fn cleared(&self, record: &Stored, at: usize) -> Stored {
        let reference = &K::REFERENCES[at];
        let Removal::Clear(clear) = &reference.removal else {
            unreachable!("only a reference that clears is cleared");
        };
        Arc::new(clear(typed::<K>(record)))
    }

    fn state(&self, record: &Stored) -> Option<&'static str> {
        K::LIFECYCLE.map(|lifecycle| (lifecycle.state)(typed::<K>(record)))
    }

    fn built_in(&self) -> Vec<Stored> {
        (K::built_in().into_iter())
            .map(|record| Arc::new(record) as Stored)
            .collect()
    }

    fn affects(&self, state: &State, record: &Stored) -> Vec<Affected> {
        K::affects(state, typed::<K>(record))
    }

    fn removal_event(&self, record: &Stored) -> Option<(SpaceId, SpaceEvent)> {
        K::removal_event(typed::<K>(record))
    }

    fn change_event(&self, old: Option<&Stored>, new: &Stored) -> Option<(SpaceId, SpaceEvent)> {
        K::change_event(old.map(typed::<K>), typed::<K>(new))
    }
}

/// Append `record` as the record `key` of `kind` in the migration that
/// `db` runs, which moves a table's rows into records. The record takes
/// the kind's shape at that migration, so the migration builds it from a
/// type of its own, which later changes to the kind's type leave alone.
pub fn put_moved(
    db: &rusqlite::Connection,
    kind: &str,
    key: &Key,
    space: Option<&SpaceId>,
    record: &impl Serialize,
) -> Result<()> {
    let now = shoal_protocol::time::UnixTime::now();
    put_moved_at(db, now, kind, key, space, record)
}

/// [`put_moved`] as a change made `at`, which a record a new database also
/// holds takes from the record itself, so that the generated schema holds
/// the same entry each time.
pub fn put_moved_at(
    db: &rusqlite::Connection,
    at: shoal_protocol::time::UnixTime,
    kind: &str,
    key: &Key,
    space: Option<&SpaceId>,
    record: &impl Serialize,
) -> Result<()> {
    crate::log::dictionaries::insert_shipped_of(db, crate::log::dictionaries::BEFORE_USAGE)?;
    let body = rmp_serde::to_vec_named(record).with_context(|| format!("encode {kind} {key}"))?;
    let change = crate::log::Packed::Put(body);
    crate::log::append_state(db, at, space, kind, key.as_str(), change)?;
    Ok(())
}

/// The records of `kind` the store keeps, as the migration that `db` runs
/// reads them to move them into another kind. Each decodes into `T`, the
/// shape the kind had at that migration, which the migration declares
/// itself.
pub fn kept_moved<T: DeserializeOwned>(
    db: &rusqlite::Connection,
    kind: &str,
) -> Result<Vec<(Key, T)>> {
    let mut kept = crate::state::load::kept(db)?;
    (kept.records.remove(kind).unwrap_or_default().into_iter())
        .map(|(key, body)| {
            let record =
                rmp_serde::from_slice(&body).with_context(|| format!("decode {kind} {key}"))?;
            Ok((key, record))
        })
        .collect()
}

/// Append the removal of the record `key` of `kind` in the migration that
/// `db` runs, which moved the record into another kind.
pub fn remove_moved(
    db: &rusqlite::Connection,
    kind: &str,
    key: &Key,
    space: Option<&SpaceId>,
) -> Result<()> {
    let now = shoal_protocol::time::UnixTime::now();
    crate::log::append_state(
        db,
        now,
        space,
        kind,
        key.as_str(),
        crate::log::Packed::Remove,
    )?;
    Ok(())
}

/// Declare a kind of record the store holds, as
/// `Name(Record) kind name { … }`, then its schema, its writer and its
/// samples: a type `Name` that stands for the kind, the type of its
/// records, and the name the log gives it. The braces hold the rest of its
/// [`Kind`](crate::kinds::Kind) impl: its `key` and whichever of its
/// space, references, indexes and lifecycle it has. The writer is a type
/// only the declaring crate makes, as `Writer::new()`, which every put and
/// remove of the kind's records takes.
///
/// A kind of core that another crate writes, since other schemas' tables
/// refer to it, declares `writer = pub Writer;`. Any crate can then make
/// the writer, so `scripts/table_owners.toml` names the crate that owns
/// it, and CI refuses `Writer::new()` outside that crate and `shoal-store`'s
/// test-support seeds.
///
/// Its test pins the record's schema and `$samples` in the schema's
/// `tests/fixtures/records`, as `<name>.kind`. A kind of a schema only
/// tests declare leaves the samples out, since no store keeps its records.
#[doc(hidden)]
#[macro_export]
macro_rules! __record_kind {
    (
        $(#[$meta:meta])*
        $vis:vis $name:ident($value:ty) kind $kind:ident { $($items:tt)* }
        schema = $schema:path;
        writer = pub $writer:ident;
        $(samples = $samples:expr $(;)?)?
    ) => {
        $crate::__record_kind! {
            @declare (
                #[expect(
                    clippy::new_without_default,
                    reason = "a Default would hide who makes the writer, which CI checks by `new`"
                )]
                pub
            ) $(#[$meta])*
            $vis $name($value) kind $kind { $($items)* }
            schema = $schema; writer = $writer; $(samples = $samples;)?
        }
    };
    (
        $(#[$meta:meta])*
        $vis:vis $name:ident($value:ty) kind $kind:ident { $($items:tt)* }
        schema = $schema:path;
        writer = $writer:ident;
        $(samples = $samples:expr $(;)?)?
    ) => {
        $crate::__record_kind! {
            @declare (pub(crate)) $(#[$meta])*
            $vis $name($value) kind $kind { $($items)* }
            schema = $schema; writer = $writer; $(samples = $samples;)?
        }
    };
    (
        @declare ($($made_by:tt)*)
        $(#[$meta:meta])*
        $vis:vis $name:ident($value:ty) kind $kind:ident {
            $($items:tt)*
        }
        schema = $schema:path;
        writer = $writer:ident;
        $(samples = $samples:expr;)?
    ) => {
        $(#[$meta])*
        $vis enum $name {}

        /// The handle that writes the kind's records, which only the crate
        /// that owns the kind makes.
        $vis struct $writer(());

        impl $writer {
            $($made_by)* const fn new() -> Self {
                Self(())
            }
        }

        impl $crate::kinds::Writer for $writer {
            type Kind = $name;
        }

        impl $name {
            /// The kind as its schema lists it.
            $vis const INFO: &'static dyn $crate::kinds::KindInfo =
                &$crate::kinds::Info::<$name>::NEW;
        }

        impl $crate::kinds::Kind for $name {
            type Record = $value;
            type Writer = $writer;
            const NAME: &'static str = stringify!($kind);

            fn info() -> &'static dyn $crate::kinds::KindInfo {
                Self::INFO
            }

            fn schema() -> &'static $crate::Schema {
                &$schema
            }

            $($items)*
        }

        $(
            #[cfg(test)]
            #[test]
            #[expect(non_snake_case, reason = "named as the kind, which is a type: a test is a value")]
            fn $name() -> $crate::__private::anyhow::Result<()> {
                let samples: Vec<$value> = $samples;
                $crate::test_support::records::pin_kind::<$name>(&samples)
            }
        )?
    };
}

#[cfg(test)]
mod tests;
