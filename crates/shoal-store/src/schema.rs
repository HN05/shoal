use anyhow::Result;
use rusqlite::Connection;

use crate::kinds::KindInfo;

mod fields;
pub(crate) mod migrate;
pub(crate) mod records;
pub(crate) mod versions;

pub use fields::{EACH, FieldChange, FieldEdit, LOG};
pub use records::{Derive, RecordEdit, Sources};

/// The release whose state the migrations of every schema start from: the
/// version it recorded of each is that schema's [`Schema::floor`].
pub const FLOOR_RELEASE: &str = "v0.27.4";

/// The floor of a schema that [`FLOOR_RELEASE`] lacked: a database without
/// it holds version 0, nothing, and takes all of its migrations.
pub const ABSENT_AT_FLOOR: i64 = 0;

/// In the order they migrate after [`CORE`](crate::CORE).
pub type Schemas = &'static [&'static Schema];

/// Failure aborts the upgrade.
pub type Rewrite = fn(&Connection) -> Result<()>;

pub enum Step {
    /// On the rows the SQL then reads or drops.
    Before(Rewrite),
    /// To fill the columns and tables the SQL added.
    After(Rewrite),
    /// Made to every row in turn, before the SQL.
    Fields(&'static [FieldEdit]),
    /// An upgrade makes them to the records of the snapshot before this
    /// version.
    Records(&'static [RecordEdit]),
}

impl Step {
    fn prepare(&self, db: &Connection) -> Result<()> {
        match self {
            Self::Before(rewrite) => rewrite(db),
            Self::Fields(edits) => fields::edit(db, edits),
            Self::After(_) | Self::Records(_) => Ok(()),
        }
    }

    fn fill(&self, db: &Connection) -> Result<()> {
        match self {
            Self::After(rewrite) => rewrite(db),
            Self::Before(_) | Self::Fields(_) | Self::Records(_) => Ok(()),
        }
    }
}

pub type Migration = (i64, &'static str, Option<Step>);

pub struct Schema {
    pub name: &'static str,
    /// The directory of the crate that declares it, from the repository
    /// root. Its `src/migrations/schema.sql` holds [`Self::generated`], its
    /// `tests/fixtures/schema_<FLOOR_RELEASE>.sql` the schema at the floor,
    /// and its `tests/fixtures/records` the pins of the records its tables
    /// hold.
    pub package: &'static str,
    /// Its last migration's, or its floor's when it has none.
    pub version: i64,
    /// The version [`FLOOR_RELEASE`] recorded, or [`ABSENT_AT_FLOOR`] for a
    /// schema that release lacked.
    pub floor: i64,
    /// In version order, each after [`Self::floor`].
    pub migrations: &'static [Migration],
    /// The migrations that rebuild a table others reference, which run on
    /// their own with foreign keys off, so dropping the old table deletes
    /// nothing that references it.
    pub rebuilds: &'static [i64],
    /// The schema the migrations make, which a new database takes in one
    /// step: SQLite checks the whole schema on every `ALTER TABLE`, so
    /// applying each migration in turn takes a good part of a second on a
    /// busy machine.
    pub generated: &'static str,
    pub kinds: &'static [&'static dyn KindInfo],
}

/// The sum of each schema's version, core's included. Every migration of
/// any schema raises it, so it orders releases as the state they read.
pub fn state_version(schemas: Schemas) -> i64 {
    (with_core(schemas).iter())
        .map(|schema| schema.version)
        .sum()
}

pub(crate) fn with_core(schemas: &[&'static Schema]) -> Vec<&'static Schema> {
    let others = schemas.iter().copied();
    std::iter::once(&crate::CORE).chain(others).collect()
}
