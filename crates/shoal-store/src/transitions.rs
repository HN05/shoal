//! The compare-and-set writers of lifecycle columns, each column declared
//! once with [`lifecycle!`](crate::lifecycle). `docs/design/daemon.md`, under
//! Transactions, says why.
use std::fmt::Display;

use anyhow::{Result, bail};
use rusqlite::OptionalExtension;
use rusqlite::types::{FromSql, ToSql};

use crate::Write;

/// A column that holds where each row's lifecycle stands, which
/// [`lifecycle!`](crate::lifecycle) declares.
pub trait LifecycleColumn {
    /// The closed set of states the column holds.
    type State: Copy + PartialEq + Display + ToSql + FromSql + 'static;
    /// The value of the key column that names one row.
    type Id: ToSql;
    const TABLE: &'static str;
    const COLUMN: &'static str;
    /// A column whose value names at most one row.
    const KEY: &'static str;
    /// Each move the column may make, from the first state to the second.
    const MOVES: &'static [(Self::State, Self::State)];
    /// The column and value that mark the rows it covers, for a lifecycle
    /// of one kind of row, such as one kind of operation. A row of another
    /// kind is [`Transition::Gone`] to it.
    const KIND: Option<(&'static str, &'static str)> = None;
}

/// What a [`transition`] found. The caller decides what each outcome means.
#[must_use]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transition<S> {
    /// The row was in one of the states it moves from, and now holds the
    /// new one.
    Moved,
    /// The row holds this state, which is none of those it moves from.
    Stale(S),
    /// No row has the key.
    Gone,
}

/// A column that a move sets in its own statement, with its value: one that
/// a `CHECK` ties to the state, or that a trigger on the move reads.
pub type Tied<'a> = (&'static str, &'a dyn ToSql);

/// Move the row `id` of `L`'s column to `to` while it holds one of `from`.
/// Refuses a move `L` does not declare; a row may always stay as it is.
pub fn transition<L: LifecycleColumn>(
    db: &Write<'_>,
    id: &L::Id,
    from: &[L::State],
    to: L::State,
) -> Result<Transition<L::State>> {
    transition_with::<L>(db, id, from, to, &[])
}

/// [`transition`], setting each column of `tied` in the move's own
/// statement, which a `CHECK` or a trigger reads with the new state.
pub fn transition_with<L: LifecycleColumn>(
    db: &Write<'_>,
    id: &L::Id,
    from: &[L::State],
    to: L::State,
    tied: &[Tied<'_>],
) -> Result<Transition<L::State>> {
    if let Some(from) = (from.iter()).find(|from| **from != to && !L::MOVES.contains(&(**from, to)))
    {
        bail!("{}.{} never moves from {from} to {to}", L::TABLE, L::COLUMN);
    }
    let (table, column, key) = (L::TABLE, L::COLUMN, L::KEY);
    let marks: Vec<String> = (0..from.len()).map(|at| format!("?{}", at + 4)).collect();
    let sets: String = (tied.iter().enumerate())
        .map(|(at, (tied, _))| format!(",{tied}=?{}", at + 4 + from.len()))
        .collect();
    let (kind, of_kind) = kind_filter::<L>(3);
    let mut values: Vec<&dyn ToSql> = vec![&to, id, &kind];
    values.extend(from.iter().map(|state| state as &dyn ToSql));
    values.extend(tied.iter().map(|(_, value)| *value));
    let moved = db.execute(
        &format!(
            "UPDATE {table} SET {column}=?1{sets} WHERE {key}=?2{of_kind} AND {column} IN ({})",
            marks.join(",")
        ),
        rusqlite::params_from_iter(values),
    )?;
    if moved > 0 {
        return Ok(Transition::Moved);
    }
    let (kind, of_kind) = kind_filter::<L>(2);
    let current = db
        .query_row(
            &format!("SELECT {column} FROM {table} WHERE {key}=?1{of_kind}"),
            rusqlite::params![id, kind],
            |row| row.get(0),
        )
        .optional()?;
    Ok(current.map_or(Transition::Gone, Transition::Stale))
}

/// The value of `L`'s kind, and the condition that binds it as parameter
/// `at`, which holds when `L` covers every row.
fn kind_filter<L: LifecycleColumn>(at: usize) -> (Option<&'static str>, String) {
    match L::KIND {
        Some((column, kind)) => (Some(kind), format!(" AND {column}=?{at}")),
        None => (None, format!(" AND ?{at} IS NULL")),
    }
}

/// Declare a lifecycle column, as
/// `Name(State) in table.column by key: Id { From => To, …; … }`: a type
/// `Name` that stands for it, the closed set `State` it holds, the key
/// column that names a row and each move it may make. `Name::transition`
/// is then the only writer that changes the column. A column whose rows
/// hold the states of several kinds, such as an operations table's, takes
/// one declaration per kind, each after its key as
/// `where kind = Kind::Value`, whose `as_str` names the kind. A kind whose
/// state never changes once its row is recorded declares no moves, as `{}`.
///
/// A column of a table outside core names the table's schema, as
/// `schema = path;` after its moves.
///
/// Its test checks that the schema has the column and the key. Its crate's
/// tests take the store's `test-support` feature.
#[macro_export]
macro_rules! lifecycle {
    (
        $(#[$meta:meta])*
        $vis:vis $name:ident($state:ty) in $table:ident.$column:ident by $key:ident: $id:ty
        $(where $kind_column:ident = $kind:path)? {
            $($from:ident => $($to:ident),+);* $(;)?
        }
        $(schema = $schema:path;)?
    ) => {
        $(#[$meta])*
        $vis enum $name {}

        impl $crate::transitions::LifecycleColumn for $name {
            type State = $state;
            type Id = $id;
            const TABLE: &'static str = stringify!($table);
            const COLUMN: &'static str = stringify!($column);
            const KEY: &'static str = stringify!($key);
            const MOVES: &'static [($state, $state)] =
                &[$($((<$state>::$from, <$state>::$to)),+),*];
            $(const KIND: Option<(&'static str, &'static str)> =
                Some((stringify!($kind_column), $kind.as_str()));)?
        }

        impl $name {
            /// Move the row `id` to `to` while it holds one of `from`,
            /// refusing a move the declaration does not allow.
            $vis fn transition(
                db: &$crate::Write<'_>,
                id: &$id,
                from: &[$state],
                to: $state,
            ) -> $crate::__private::anyhow::Result<$crate::transitions::Transition<$state>> {
                $crate::transitions::transition::<Self>(db, id, from, to)
            }

            /// [`Self::transition`], also setting each column of `tied` in
            /// the move's own statement.
            $vis fn transition_with(
                db: &$crate::Write<'_>,
                id: &$id,
                from: &[$state],
                to: $state,
                tied: &[$crate::transitions::Tied<'_>],
            ) -> $crate::__private::anyhow::Result<$crate::transitions::Transition<$state>> {
                $crate::transitions::transition_with::<Self>(db, id, from, to, tied)
            }
        }

        #[cfg(test)]
        #[test]
        #[expect(non_snake_case, reason = "named as the lifecycle, which is a type: a test is a value")]
        fn $name() -> $crate::__private::anyhow::Result<()> {
            let schema = $crate::__schema_or_core!($($schema)?);
            $crate::test_support::lifecycles::declared::<$name>(schema)
        }
    };
}

#[cfg(test)]
mod tests;
