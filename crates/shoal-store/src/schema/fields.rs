//! Renames and drops of a stored record's fields, which a migration declares
//! as a [`Step::Fields`](super::Step::Fields) instead of rewriting the rows
//! itself.
use anyhow::{Context, Result, bail};
use rusqlite::Connection;
use rusqlite::functions::FunctionFlags;
use serde_json::{Map, Value};

/// The SQL function that returns a record with an edit made, or null when
/// the edit leaves it as it is.
const EDITED: &str = "shoal_edited_record";

/// A change to one field of the records that a column holds.
pub struct FieldEdit {
    pub table: &'static str,
    pub column: &'static str,
    /// The field's names from the record's top, through the objects that
    /// hold it.
    pub path: &'static [&'static str],
    pub change: FieldChange,
}

/// What a [`FieldEdit`] does to its field.
pub enum FieldChange {
    /// The field takes this name in the object that holds it.
    Rename(&'static str),
    /// The field goes.
    Drop,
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
    let Some(object) = holder(&mut record, parents) else {
        return Ok(None);
    };
    let Some(value) = object.remove(*name) else {
        return Ok(None);
    };
    if let FieldChange::Rename(to) = field.change {
        if object.contains_key(to) {
            bail!("a record holds both {name} and {to}");
        }
        object.insert(to.to_owned(), value);
    }
    Ok(Some(record.to_string()))
}

/// The object at `path` of `record`, unless `record` lacks one there, as a
/// record of another kind does.
fn holder<'a>(record: &'a mut Value, path: &[&str]) -> Option<&'a mut Map<String, Value>> {
    let mut object = record.as_object_mut()?;
    for name in path {
        object = object.get_mut(*name)?.as_object_mut()?;
    }
    Some(object)
}

#[cfg(test)]
mod tests;
