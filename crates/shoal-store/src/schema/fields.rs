//! Renames and drops of a stored record's fields, and renames of their
//! values, which a migration declares as a [`Step::Fields`](super::Step::Fields)
//! instead of rewriting the rows itself.
use anyhow::{Context, Result, bail};
use rusqlite::Connection;
use rusqlite::functions::FunctionFlags;
use serde_json::{Map, Value};

/// The SQL function that returns a record with an edit made, or null when
/// the edit leaves it as it is.
const EDITED: &str = "shoal_edited_record";

/// The step of a [`FieldEdit`]'s path that goes through each item of an
/// array.
pub const EACH: &str = "[]";

/// A change to one field of the records that a column holds.
pub struct FieldEdit {
    pub table: &'static str,
    pub column: &'static str,
    /// The field's names from the record's top, through the objects that
    /// hold it, with [`EACH`] for the items of an array.
    pub path: &'static [&'static str],
    pub change: FieldChange,
}

/// What a [`FieldEdit`] does to its field.
pub enum FieldChange {
    /// The field takes this name in the object that holds it.
    Rename(&'static str),
    /// The field goes.
    Drop,
    /// The field's value `from`, or each item `from` of the array it holds,
    /// becomes `to`, as when a closed set renames a member.
    Value {
        from: &'static str,
        to: &'static str,
    },
}

impl FieldEdit {
    /// Rename the field at `path` of `table.column`'s records to `name`.
    pub const fn rename(
        table: &'static str,
        column: &'static str,
        path: &'static [&'static str],
        name: &'static str,
    ) -> Self {
        let change = FieldChange::Rename(name);
        Self {
            table,
            column,
            path,
            change,
        }
    }

    /// Drop the field at `path` of `table.column`'s records.
    pub const fn drop(
        table: &'static str,
        column: &'static str,
        path: &'static [&'static str],
    ) -> Self {
        let change = FieldChange::Drop;
        Self {
            table,
            column,
            path,
            change,
        }
    }

    /// Rename the value `from` of the field at `path` of `table.column`'s
    /// records, or of the items of its array, to `to`.
    pub const fn value(
        table: &'static str,
        column: &'static str,
        path: &'static [&'static str],
        from: &'static str,
        to: &'static str,
    ) -> Self {
        let change = FieldChange::Value { from, to };
        Self {
            table,
            column,
            path,
            change,
        }
    }
}

/// Make each of `edits` in turn to every row of its column in `db`.
pub(super) fn edit(db: &Connection, edits: &'static [FieldEdit]) -> Result<()> {
    for field in edits {
        edit_rows(db, field).with_context(|| {
            format!(
                "edit {} of {}.{}",
                field.path.join("."),
                field.table,
                field.column
            )
        })?;
    }
    Ok(())
}

/// Make `field` to every row whose record it changes, so that a trigger
/// fires only for those.
fn edit_rows(db: &Connection, field: &'static FieldEdit) -> Result<()> {
    let flags = FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC;
    db.create_scalar_function(EDITED, 1, flags, move |context| {
        let text: Option<String> = context.get(0)?;
        let edited = text.map(|text| edited(&text, field)).transpose();
        edited
            .map(Option::flatten)
            .map_err(|error| rusqlite::Error::UserFunctionError(format!("{error:#}").into()))
    })?;
    let (table, column) = (field.table, field.column);
    let updated = db.execute(
        &format!(
            r#"UPDATE "{table}" SET "{column}"={EDITED}("{column}")
            WHERE {EDITED}("{column}") IS NOT NULL"#
        ),
        [],
    );
    db.remove_function(EDITED, 1)?;
    updated?;
    Ok(())
}

/// The record `text` with `field` edited, or `None` where the record lacks
/// the field.
fn edited(text: &str, field: &FieldEdit) -> Result<Option<String>> {
    let mut record: Value = serde_json::from_str(text).context("a record holds no JSON")?;
    let Some((name, parents)) = field.path.split_last() else {
        bail!("a field edit names no field");
    };
    let mut changed = false;
    for object in holders(&mut record, parents) {
        changed |= field.change.make(object, name)?;
    }
    Ok(changed.then(|| record.to_string()))
}

impl FieldChange {
    /// Make the change to the field `name` of `object`, and say whether it
    /// changed the object.
    fn make(&self, object: &mut Map<String, Value>, name: &str) -> Result<bool> {
        match *self {
            Self::Rename(to) => {
                let Some(value) = object.remove(name) else {
                    return Ok(false);
                };
                if object.contains_key(to) {
                    bail!("a record holds both {name} and {to}");
                }
                object.insert(to.to_owned(), value);
                Ok(true)
            }
            Self::Drop => Ok(object.remove(name).is_some()),
            Self::Value { from, to } => Ok(match object.get_mut(name) {
                Some(Value::Array(items)) => (items.iter_mut())
                    .map(|item| renamed(item, from, to))
                    .fold(false, |changed, one| changed | one),
                Some(value) => renamed(value, from, to),
                None => false,
            }),
        }
    }
}

/// Make `value` `to` where it is `from`, and say whether it was.
fn renamed(value: &mut Value, from: &str, to: &str) -> bool {
    let matches = value.as_str() == Some(from);
    if matches {
        *value = Value::from(to);
    }
    matches
}

/// The objects at `path` of `value`: none where `value` lacks one there, as
/// a record of another kind does, and one for each item an [`EACH`] step
/// passes through.
fn holders<'a>(value: &'a mut Value, path: &[&str]) -> Vec<&'a mut Map<String, Value>> {
    let Some((step, rest)) = path.split_first() else {
        return value.as_object_mut().into_iter().collect();
    };
    match value {
        Value::Array(items) if *step == EACH => (items.iter_mut())
            .flat_map(|item| holders(item, rest))
            .collect(),
        Value::Object(object) if *step != EACH => match object.get_mut(*step) {
            Some(inner) => holders(inner, rest),
            None => Vec::new(),
        },
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests;
