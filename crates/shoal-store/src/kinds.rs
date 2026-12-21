use std::{any::Any, fmt, marker::PhantomData, sync::Arc};

use anyhow::{Context, Result};
use serde::{Serialize, de::DeserializeOwned};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::events::SpaceEvent;
use shoal_protocol::subscriptions::changes::Affected;

use crate::schema::Schema;
use crate::state::State;

#[doc(hidden)]
pub type Stored = Arc<dyn Any + Send + Sync>;

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Key(String);

impl Key {
    pub fn new(text: impl Into<String>) -> Self {
        Self(text.into())
    }

    /// The JSON array of the parts, so that no part can run into the next.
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnRemove {
    Refuse,
    Cascade,
    /// As SQL's `ON DELETE SET NULL` leaves a row.
    Clear,
}

pub struct Reference<R> {
    pub name: &'static str,
    pub target: &'static str,
    pub removal: Removal<R>,
    pub key: fn(&R) -> Option<Key>,
}

pub enum Removal<R> {
    Refuse,
    Cascade,
    Clear(fn(&R) -> R),
}

impl<R> Removal<R> {
    pub const fn on_remove(&self) -> OnRemove {
        match self {
            Self::Refuse => OnRemove::Refuse,
            Self::Cascade => OnRemove::Cascade,
            Self::Clear(_) => OnRemove::Clear,
        }
    }
}

impl<R> Reference<R> {
    pub const fn kind<K: Kind>(
        name: &'static str,
        key: fn(&R) -> Option<Key>,
        on_remove: OnRemove,
    ) -> Self {
        Self::new(name, K::NAME, key, on_remove)
    }

    pub const fn kind_cleared<K: Kind>(
        name: &'static str,
        key: fn(&R) -> Option<Key>,
        clear: fn(&R) -> R,
    ) -> Self {
        Self::clearing(name, K::NAME, key, clear)
    }

    const fn new(
        name: &'static str,
        target: &'static str,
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
        target: &'static str,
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

/// A record it maps to no key stays out of it.
pub struct Index<R> {
    pub name: &'static str,
    pub key: fn(&R) -> Option<Key>,
}

/// Each move goes from the first state to the second. A record may always
/// keep its state.
pub struct Lifecycle<R> {
    pub field: &'static str,
    pub state: fn(&R) -> &'static str,
    pub moves: &'static [(&'static str, &'static str)],
}

pub trait Kind: Sized + 'static {
    /// Encoded as MessagePack with named fields.
    type Record: Serialize + DeserializeOwned + Send + Sync + 'static;
    /// Only the owner crate makes it.
    type Writer: Writer<Kind = Self>;
    /// The name the change log and the snapshots give the kind.
    const NAME: &'static str;
    const REFERENCES: &'static [Reference<Self::Record>] = &[];
    /// Each maps at most one record to each key.
    const UNIQUE: &'static [Index<Self::Record>] = &[];
    const INDEXES: &'static [Index<Self::Record>] = &[];
    const LIFECYCLE: Option<Lifecycle<Self::Record>> = None;

    fn info() -> &'static dyn KindInfo;

    fn schema() -> &'static Schema;

    fn key(record: &Self::Record) -> Key;

    fn space(_record: &Self::Record) -> Option<SpaceId> {
        None
    }

    /// Before the log's first entry, such as the built-in spaces.
    fn built_in() -> Vec<Self::Record> {
        Vec::new()
    }

    /// Read from `state` as the change leaves it or as it was before. The
    /// records of the space the record belongs to, unless the kind says
    /// otherwise.
    fn affects(_state: &State, record: &Self::Record) -> Vec<Affected> {
        Self::space(record)
            .map(Affected::Space)
            .into_iter()
            .collect()
    }

    /// Whether a writer or a cascade removes it.
    fn removal_event(_record: &Self::Record) -> Option<(SpaceId, SpaceEvent)> {
        None
    }

    /// None before the record's first put.
    fn change_event(
        _old: Option<&Self::Record>,
        _new: &Self::Record,
    ) -> Option<(SpaceId, SpaceEvent)> {
        None
    }
}

/// Its owner crate alone makes one, so the compiler keeps other crates from
/// writing them.
pub trait Writer: 'static {
    type Kind: Kind;
}

/// In the order its kind declares them.
#[doc(hidden)]
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Keys {
    pub unique: Vec<Option<Key>>,
    pub indexes: Vec<Option<Key>>,
    pub references: Vec<Option<Key>>,
}

#[doc(hidden)]
#[derive(Debug, Clone, Copy)]
pub struct Referring {
    pub name: &'static str,
    pub target: &'static str,
    pub on_remove: OnRemove,
}

pub trait KindInfo: Send + Sync + 'static {
    fn name(&self) -> &'static str;

    fn schema(&self) -> &'static Schema;

    /// Its unique indexes' names, then its other indexes'.
    fn index_names(&self) -> (Vec<&'static str>, Vec<&'static str>);

    /// In the order [`Keys::references`] keeps.
    #[doc(hidden)]
    fn referring(&self) -> Vec<Referring>;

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

pub struct Info<K>(PhantomData<fn() -> K>);

impl<K> Info<K> {
    pub const NEW: Self = Self(PhantomData);
}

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

/// The record takes the kind's shape at that migration, so the migration
/// builds it from a type of its own, which later changes to the kind's type
/// leave alone.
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

/// A record a new database also holds takes `at` from the record itself,
/// so that the generated schema holds the same entry each time.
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

/// Each decodes into `T`, the shape the kind had at that migration, which
/// the migration declares itself.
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
/// A kind of core that another crate writes, since other schemas' records
/// refer to it, declares `writer = pub Writer;`. Any crate can then make
/// the writer, so `scripts/record_writers.toml` names the crate that owns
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

        /// Only the crate that owns the kind makes it.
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
