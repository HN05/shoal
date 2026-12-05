//! A schema: the tables one crate owns, with the migrations that bring them
//! to the version this build writes. `docs/design/daemon.md`, under
//! Migrations, says how the store keeps several.
use anyhow::Result;
use rusqlite::Connection;

use crate::kinds::KindInfo;

mod fields;
pub(crate) mod migrate;
pub(crate) mod records;
pub(crate) mod versions;

pub use crate::boundary::TableReference;
pub use fields::{EACH, FieldChange, FieldEdit, LOG};
pub use records::RecordEdit;

/// The release whose state the migrations of every schema start from: the
/// version it recorded of each is that schema's [`Floor`].
pub const FLOOR_RELEASE: &str = "v0.21.0";

/// The schemas a store keeps beside [`CORE`](crate::CORE), in the order
/// they migrate after it.
pub type Schemas = &'static [&'static Schema];

/// Rust that checks or changes rows where SQL cannot; failure aborts the
/// upgrade.
pub type Rewrite = fn(&Connection) -> Result<()>;

/// When a migration's [`Rewrite`] runs.
pub enum Step {
    /// Before its SQL, on the rows the SQL then reads or drops.
    Before(Rewrite),
    /// After its SQL, to fill the columns and tables it added.
    After(Rewrite),
    /// Before its SQL, renames and drops of the fields of stored records,
    /// made to every row in turn.
    Fields(&'static [FieldEdit]),
    /// Changes to the records of kinds, which an upgrade makes to the
    /// records of the snapshot before this version.
    Records(&'static [RecordEdit]),
}

impl Step {
    /// Run what the step runs before its migration's SQL.
    fn prepare(&self, db: &Connection) -> Result<()> {
        match self {
            Self::Before(rewrite) => rewrite(db),
            Self::Fields(edits) => fields::edit(db, edits),
            Self::After(_) | Self::Records(_) => Ok(()),
        }
    }

    /// Run what the step runs after its migration's SQL.
    fn fill(&self, db: &Connection) -> Result<()> {
        match self {
            Self::After(rewrite) => rewrite(db),
            Self::Before(_) | Self::Fields(_) | Self::Records(_) => Ok(()),
        }
    }
}

/// A migration: the version it writes, its SQL and the Rust it runs.
pub type Migration = (i64, &'static str, Option<Step>);

/// The tables and record kinds one crate owns, with their migrations and
/// the schema they make.
pub struct Schema {
    /// The name `schema_versions` records its version under.
    pub name: &'static str,
    /// The directory of the crate that declares it, from the repository
    /// root. Its `src/migrations/schema.sql` holds [`Self::generated`], and
    /// its `tests/fixtures/records` the pins of the records its tables hold.
    pub package: &'static str,
    /// The version this build writes: its last migration's, or its floor's
    /// when it has none.
    pub version: i64,
    pub floor: Floor,
    /// Its migrations in version order, each after [`Self::floor`].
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
    /// The tables and views that its migrations make but other schemas
    /// own, which they keep making until the floor rises past the
    /// migrations.
    pub handed_over: &'static [HandedOver],
    /// The kinds of the records it holds in memory.
    pub kinds: &'static [&'static dyn KindInfo],
    /// The columns of its tables that refer to records of kinds, as their
    /// foreign keys would.
    pub table_references: &'static [TableReference],
}

/// The tables and views one schema owns that another's migrations make.
pub struct HandedOver {
    /// The name of the schema that owns them.
    pub to: &'static str,
    pub tables: &'static [&'static str],
}

impl Schema {
    /// The schema that owns `table`, which this schema's migrations make
    /// for it, or none when it hands `table` over to none.
    pub fn handed_over_to(&self, table: &str) -> Option<&'static str> {
        (self.handed_over.iter())
            .find(|handed| handed.tables.contains(&table))
            .map(|handed| handed.to)
    }
}

/// The version of a schema that [`FLOOR_RELEASE`] recorded.
pub enum Floor {
    /// The release recorded this version.
    At(i64),
    /// The release kept the schema's tables in core, whose migrations make
    /// what the schema's version 1 holds.
    InCore,
}

impl Floor {
    /// The schema's version at the floor, or once core holds its tables.
    pub const fn version(&self) -> i64 {
        match self {
            Self::At(version) => *version,
            Self::InCore => 1,
        }
    }
}

/// The version of the state that a build keeping `schemas` writes: the sum
/// of each schema's version, core's included. Every migration of any schema
/// raises it, so it orders releases as the state they read.
pub fn state_version(schemas: Schemas) -> i64 {
    (with_core(schemas).iter())
        .map(|schema| schema.version)
        .sum()
}

/// [`CORE`](crate::CORE), then `schemas`, in the order they migrate.
pub(crate) fn with_core(schemas: &[&'static Schema]) -> Vec<&'static Schema> {
    let others = schemas.iter().copied();
    std::iter::once(&crate::CORE).chain(others).collect()
}
