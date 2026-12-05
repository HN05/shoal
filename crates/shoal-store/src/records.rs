//! The records the store keeps as JSON in the tables that have not moved
//! into its records, each declared once with
//! [`stored_record!`](crate::stored_record) with its type and columns.
//! `docs/design/daemon.md`, under Stored JSON, says why.
use std::marker::PhantomData;

use rusqlite::ToSql;
use rusqlite::types::{FromSql, FromSqlError, FromSqlResult, ToSqlOutput, ValueRef};
use serde::{Serialize, de::DeserializeOwned};

/// A record that JSON columns of the store hold, which
/// [`stored_record!`](crate::stored_record) declares.
pub trait StoredRecord {
    /// The type whose JSON the columns hold.
    type Value: Serialize + DeserializeOwned;

    /// Each column that holds it, as its table and column.
    const COLUMNS: &'static [(&'static str, &'static str)];
}

/// A value of the record `R` as its columns hold it: the only way to write
/// it into them, and the way to read it back.
pub struct Json<R: StoredRecord>(R::Value, PhantomData<R>);

impl<R: StoredRecord> Json<R> {
    pub fn new(value: R::Value) -> Self {
        Self(value, PhantomData)
    }

    pub fn into_inner(self) -> R::Value {
        self.0
    }

    /// The record `text`, its columns' JSON, holds.
    pub fn decode(text: &str) -> serde_json::Result<R::Value> {
        serde_json::from_str(text)
    }
}

impl<R: StoredRecord> ToSql for Json<R> {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        let text = serde_json::to_string(&self.0)
            .map_err(|error| rusqlite::Error::ToSqlConversionFailure(error.into()))?;
        Ok(ToSqlOutput::from(text))
    }
}

impl<R: StoredRecord> FromSql for Json<R> {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        Self::decode(value.as_str()?)
            .map(Self::new)
            .map_err(|error| FromSqlError::Other(error.into()))
    }
}

/// Declare a record that JSON columns hold, as
/// `Name(Value) in table.column, …; samples = …`: a type `Name` that stands
/// for it, the type `Value` whose JSON they hold, and its columns. Writers
/// bind [`Json`]`<Name>`, and readers decode it.
///
/// A record of a table outside core names the table's schema, as
/// `schema = path;` before its samples.
///
/// Its test pins the record's schema and `$samples` for each column in the
/// schema's `tests/fixtures/records`, and checks that the schema marks the
/// column. Its crate's tests take the store's `test-support` feature.
///
/// A record the store holds in memory instead declares its kind, as
/// `Name(Value) kind name { … }`, which
/// [`kinds`](crate::kinds) describes.
#[macro_export]
macro_rules! stored_record {
    (
        $(#[$meta:meta])*
        $vis:vis $name:ident($value:ty) kind $($rest:tt)*
    ) => {
        $crate::__record_kind! {
            $(#[$meta])*
            $vis $name($value) kind $($rest)*
        }
    };
    (
        $(#[$meta:meta])*
        $vis:vis $name:ident($value:ty) in $($table:ident.$column:ident),+;
        $(schema = $schema:path;)?
        samples = $samples:expr $(;)?
    ) => {
        $(#[$meta])*
        $vis enum $name {}

        impl $crate::records::StoredRecord for $name {
            type Value = $value;
            const COLUMNS: &'static [(&'static str, &'static str)] =
                &[$((stringify!($table), stringify!($column))),+];
        }

        #[cfg(test)]
        #[test]
        #[expect(non_snake_case, reason = "named as the record, which is a type: a test is a value")]
        fn $name() -> $crate::__private::anyhow::Result<()> {
            let samples: Vec<$value> = $samples;
            let schema = $crate::__schema_or_core!($($schema)?);
            $crate::test_support::records::pin::<$name>(schema, &samples)
        }
    };
}

/// The schema a [`stored_record!`](crate::stored_record) or a
/// [`lifecycle!`](crate::lifecycle) names, core when it names none.
#[doc(hidden)]
#[macro_export]
macro_rules! __schema_or_core {
    () => {
        &$crate::CORE
    };
    ($schema:path) => {
        &$schema
    };
}
