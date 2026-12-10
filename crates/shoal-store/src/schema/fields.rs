//! Renames, drops and additions of a stored record's fields, and renames of
//! their values, which a migration declares as a
//! [`Step::Fields`](super::Step::Fields) instead of rewriting the rows itself.
use anyhow::{Context, Result, bail};
use rusqlite::Connection;
use rusqlite::functions::FunctionFlags;
use serde_json::{Map, Value};
use shoal_protocol::change_log::EntryClass;

/// The SQL function that returns a record with an edit made, or null when
/// the edit leaves it as it is.
const EDITED: &str = "shoal_edited_record";

/// The step of a [`FieldEdit`]'s path that goes through each item of an
/// array.
pub const EACH: &str = "[]";

/// The table whose records [`FieldEdit`]s of the change log name, with the
/// class of its entries as their column, as `log.journal`.
pub const LOG: &str = "log";

/// A change to one field of the records that a column holds, or of the
/// bodies of one class of the change log's entries.
pub struct FieldEdit {
    pub table: &'static str,
    pub column: &'static str,
    /// The field's names from the record's top, through the objects that
    /// hold it, with [`EACH`] for the items of an array.
    pub path: &'static [&'static str],
    pub change: FieldChange,
    /// SQL over the table's columns that holds for the rows to edit; every
    /// row when `None`.
    pub rows: Option<&'static str>,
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
    /// The field joins each object at its path that lacks it, with this
    /// value as JSON, as when a record gains a field every row must hold.
    Insert(&'static str),
    /// The field is added, as a copy of the value its object holds as this
    /// field, in each object that holds that one.
    Copy(&'static str),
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
            rows: None,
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
            rows: None,
        }
    }

    /// Add the field at `path` of `table.column`'s records, as a copy of
    /// the field `from` of the object that holds it.
    pub const fn copy(
        table: &'static str,
        column: &'static str,
        path: &'static [&'static str],
        from: &'static str,
    ) -> Self {
        let change = FieldChange::Copy(from);
        Self {
            table,
            column,
            path,
            change,
            rows: None,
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
            rows: None,
        }
    }

    /// This edit, made only to the rows for which `rows`, SQL over the
    /// table's columns, holds.
    pub const fn only(self, rows: &'static str) -> Self {
        Self {
            rows: Some(rows),
            ..self
        }
    }

    /// Add the field at `path` of `table.column`'s records, with `value` as
    /// JSON, to each object there that lacks it.
    pub const fn insert(
        table: &'static str,
        column: &'static str,
        path: &'static [&'static str],
        value: &'static str,
    ) -> Self {
        let change = FieldChange::Insert(value);
        Self {
            table,
            column,
            path,
            change,
            rows: None,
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
/// fires only for those, or to every body of the change log's class it
/// names.
fn edit_rows(db: &Connection, field: &'static FieldEdit) -> Result<()> {
    if field.table == LOG {
        if field.rows.is_some() {
            bail!("an edit of the change log edits every body of its class");
        }
        let class: EntryClass = (serde_json::from_value(field.column.into()))
            .with_context(|| format!("the change log has no class {}", field.column))?;
        return crate::log::rewrite(db, class, |_, record| edited(record, field));
    }
    let flags = FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC;
    db.create_scalar_function(EDITED, 1, flags, move |context| {
        let text: Option<String> = context.get(0)?;
        let edited = text.map(|text| edited_text(&text, field)).transpose();
        edited
            .map(Option::flatten)
            .map_err(|error| rusqlite::Error::UserFunctionError(format!("{error:#}").into()))
    })?;
    let (table, column) = (field.table, field.column);
    let rows = field.rows.unwrap_or("1");
    let updated = db.execute(
        &format!(
            r#"UPDATE "{table}" SET "{column}"={EDITED}("{column}")
            WHERE ({rows}) AND {EDITED}("{column}") IS NOT NULL"#
        ),
        [],
    );
    db.remove_function(EDITED, 1)?;
    updated?;
    Ok(())
}

/// The record `text` with `field` edited, or `None` where the record lacks
/// the field.
fn edited_text(text: &str, field: &FieldEdit) -> Result<Option<String>> {
    let record: Value = serde_json::from_str(text).context("a record holds no JSON")?;
    Ok(edited(record, field)?.map(|record| record.to_string()))
}

/// `record` with `field` edited, or `None` where the record lacks the
/// field.
fn edited(mut record: Value, field: &FieldEdit) -> Result<Option<Value>> {
    let Some((name, parents)) = field.path.split_last() else {
        bail!("a field edit names no field");
    };
    let mut changed = false;
    for object in holders(&mut record, parents) {
        changed |= field.change.make(object, name)?;
    }
    Ok(changed.then_some(record))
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
            Self::Insert(value) => {
                if object.contains_key(name) {
                    return Ok(false);
                }
                let value = serde_json::from_str(value)
                    .with_context(|| format!("the value of {name} is no JSON"))?;
                object.insert(name.to_owned(), value);
                Ok(true)
            }
            Self::Copy(from) => {
                let Some(value) = object.get(from).cloned() else {
                    return Ok(false);
                };
                if object.contains_key(name) {
                    bail!("a record holds both {from} and {name}");
                }
                object.insert(name.to_owned(), value);
                Ok(true)
            }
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
