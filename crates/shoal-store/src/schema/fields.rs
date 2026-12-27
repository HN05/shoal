use anyhow::{Context, Result, bail};
use rusqlite::Connection;
use rusqlite::functions::FunctionFlags;
use serde_json::{Map, Value};
use shoal_protocol::change_log::EntryClass;

/// Returns null when the edit leaves the record as it is.
const EDITED: &str = "shoal_edited_record";

pub const EACH: &str = "[]";

/// With the class of its entries as their column, as `log.journal`.
pub const LOG: &str = "log";

/// Edits the records a column holds, or the bodies of one class of the
/// change log's entries.
pub struct FieldEdit {
    pub table: &'static str,
    pub column: &'static str,
    /// From the record's top, through the objects that hold it, with [`EACH`]
    /// for the items of an array.
    pub path: &'static [&'static str],
    pub change: FieldChange,
    /// Every row when `None`.
    pub rows: Option<&'static str>,
}

pub enum FieldChange {
    Rename(&'static str),
    Drop,
    /// Each item `from` of an array the field holds becomes `to` too, as when a
    /// closed set renames a member.
    Value {
        from: &'static str,
        to: &'static str,
    },
    /// Joins each object at its path that lacks it, with this value as JSON.
    Insert(&'static str),
    /// A copy of the value its object holds as this field, in each object that
    /// holds that one.
    Copy(&'static str),
    /// Takes this value out of an array the field holds, or drops the field
    /// where it holds the value itself, as when a closed set loses a member.
    Remove(&'static str),
}

impl FieldEdit {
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

    /// `rows` is SQL over the table's columns.
    pub const fn only(self, rows: &'static str) -> Self {
        Self {
            rows: Some(rows),
            ..self
        }
    }

    /// Adds it only to the objects there that lack it.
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

/// Edits only the rows whose record it changes, so that a trigger fires only
/// for those.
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

/// `None` where the record lacks the field.
fn edited_text(text: &str, field: &FieldEdit) -> Result<Option<String>> {
    let record: Value = serde_json::from_str(text).context("a record holds no JSON")?;
    Ok(edited(record, field)?.map(|record| record.to_string()))
}

/// `None` where the record lacks the field.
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
    /// Returns whether it changed the object.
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
            Self::Remove(member) => match object.get_mut(name) {
                Some(Value::Array(items)) => {
                    let before = items.len();
                    items.retain(|item| item.as_str() != Some(member));
                    Ok(items.len() != before)
                }
                Some(value) if value.as_str() == Some(member) => Ok(object.remove(name).is_some()),
                _ => Ok(false),
            },
        }
    }
}

/// Returns whether it was.
fn renamed(value: &mut Value, from: &str, to: &str) -> bool {
    let matches = value.as_str() == Some(from);
    if matches {
        *value = Value::from(to);
    }
    matches
}

/// None where `value` lacks one there, as a record of another kind does,
/// and one for each item an [`EACH`] step passes through.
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
