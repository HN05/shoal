//! The migrations of record kinds: an upgrade decodes each record as a
//! dynamic MessagePack value and makes each [`RecordEdit`] of the steps
//! after the version its snapshot holds, before any code decodes it into
//! its type.
use std::collections::BTreeMap;

use anyhow::{Context, Result, bail};
use rmpv::Value;

use super::{EACH, FieldChange, Schema, Step};
use crate::kinds::{Key, KindInfo};
use crate::state::load::Kept;

/// A change to the records of one kind, which a migration declares as a
/// [`Step::Records`].
pub enum RecordEdit {
    /// A rename or drop of a field, or a rename of its value, at `path`
    /// from the record's top, as [`FieldEdit`](super::FieldEdit) makes one
    /// in a column.
    Field {
        kind: &'static str,
        path: &'static [&'static str],
        change: FieldChange,
    },
    /// Rust that rewrites what fields cannot.
    Rewrite {
        kind: &'static str,
        rewrite: fn(&mut Value) -> Result<()>,
    },
}

impl RecordEdit {
    fn kind(&self) -> &'static str {
        match self {
            Self::Field { kind, .. } | Self::Rewrite { kind, .. } => kind,
        }
    }

    fn make(&self, record: &mut Value) -> Result<()> {
        match self {
            Self::Field { path, change, .. } => {
                let Some((name, parents)) = path.split_last() else {
                    bail!("a field edit names no field");
                };
                for object in holders(record, parents) {
                    change.make_packed(object, name)?;
                }
                Ok(())
            }
            Self::Rewrite { rewrite, .. } => rewrite(record),
        }
    }
}

/// Migrate the records of each of `kinds` in `kept` through the record
/// edits of its schema after the version the snapshot holds, or through
/// all of them for a kind the snapshot lacks, and say whether any edit
/// ran.
pub(crate) fn migrate(kept: &mut Kept, kinds: &[&'static dyn KindInfo]) -> Result<bool> {
    let mut migrated = false;
    for info in kinds {
        let after = kept.versions.get(info.name()).copied();
        let edits = edits_after(info.schema(), info.name(), after);
        if edits.is_empty() {
            continue;
        }
        if let Some(records) = kept.records.get_mut(info.name()) {
            migrate_records(records, &edits).with_context(|| format!("migrate {}", info.name()))?;
        }
        migrated = true;
    }
    Ok(migrated)
}

/// The edits of `kind` in `schema`'s migrations after `after`, in order.
fn edits_after(schema: &Schema, kind: &str, after: Option<i64>) -> Vec<&'static RecordEdit> {
    let after = after.unwrap_or(i64::MIN);
    (schema.migrations.iter())
        .filter(|(version, ..)| *version > after)
        .filter_map(|(_, _, step)| match step {
            Some(Step::Records(edits)) => Some(*edits),
            _ => None,
        })
        .flatten()
        .filter(|edit| edit.kind() == kind)
        .collect()
}

fn migrate_records(records: &mut BTreeMap<Key, Vec<u8>>, edits: &[&RecordEdit]) -> Result<()> {
    for (key, body) in records.iter_mut() {
        let mut record = rmpv::decode::read_value(&mut body.as_slice())
            .with_context(|| format!("decode {key}"))?;
        for edit in edits {
            edit.make(&mut record)
                .with_context(|| format!("edit {key}"))?;
        }
        let mut edited = Vec::new();
        rmpv::encode::write_value(&mut edited, &record)?;
        *body = edited;
    }
    Ok(())
}

impl FieldChange {
    /// Make the change to the field `name` of the map `object`.
    fn make_packed(&self, object: &mut Vec<(Value, Value)>, name: &str) -> Result<()> {
        let at = |object: &Vec<(Value, Value)>, name: &str| {
            object
                .iter()
                .position(|(field, _)| field.as_str() == Some(name))
        };
        match *self {
            Self::Rename(to) => {
                let Some(found) = at(object, name) else {
                    return Ok(());
                };
                if at(object, to).is_some() {
                    bail!("a record holds both {name} and {to}");
                }
                object[found].0 = Value::from(to);
            }
            Self::Drop => {
                if let Some(found) = at(object, name) {
                    object.remove(found);
                }
            }
            Self::Value { from, to } => {
                if let Some(found) = at(object, name) {
                    match &mut object[found].1 {
                        Value::Array(items) => {
                            items.iter_mut().for_each(|item| renamed(item, from, to))
                        }
                        value => renamed(value, from, to),
                    }
                }
            }
            Self::Insert(value) => {
                if at(object, name).is_none() {
                    let value: serde_json::Value = serde_json::from_str(value)
                        .with_context(|| format!("the value of {name} is no JSON"))?;
                    object.push((Value::from(name), packed(value)));
                }
            }
            Self::Copy(from) => {
                let Some(found) = at(object, from) else {
                    return Ok(());
                };
                if at(object, name).is_some() {
                    bail!("a record holds both {from} and {name}");
                }
                let value = object[found].1.clone();
                object.push((Value::from(name), value));
            }
        }
        Ok(())
    }
}

/// `value` as a MessagePack value, as the store packs a record.
fn packed(value: serde_json::Value) -> Value {
    use serde_json::Value as Json;
    match value {
        Json::Null => Value::Nil,
        Json::Bool(flag) => Value::from(flag),
        Json::Number(number) => match (number.as_u64(), number.as_i64()) {
            (Some(unsigned), _) => Value::from(unsigned),
            (None, Some(signed)) => Value::from(signed),
            (None, None) => Value::from(number.as_f64().unwrap_or_default()),
        },
        Json::String(text) => Value::from(text),
        Json::Array(items) => Value::Array(items.into_iter().map(packed).collect()),
        Json::Object(fields) => Value::Map(
            (fields.into_iter())
                .map(|(name, value)| (Value::from(name), packed(value)))
                .collect(),
        ),
    }
}

fn renamed(value: &mut Value, from: &str, to: &str) {
    if value.as_str() == Some(from) {
        *value = Value::from(to);
    }
}

/// The maps at `path` of `value`, one for each item an [`EACH`] step
/// passes through.
fn holders<'a>(value: &'a mut Value, path: &[&str]) -> Vec<&'a mut Vec<(Value, Value)>> {
    let Some((step, rest)) = path.split_first() else {
        return match value {
            Value::Map(object) => vec![object],
            _ => Vec::new(),
        };
    };
    match value {
        Value::Array(items) if *step == EACH => (items.iter_mut())
            .flat_map(|item| holders(item, rest))
            .collect(),
        Value::Map(object) if *step != EACH => {
            match object
                .iter_mut()
                .find(|(field, _)| field.as_str() == Some(step))
            {
                Some((_, inner)) => holders(inner, rest),
                None => Vec::new(),
            }
        }
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests;
