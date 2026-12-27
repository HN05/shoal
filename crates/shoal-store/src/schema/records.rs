use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result, bail, ensure};
use rmpv::Value;

use super::{EACH, FieldChange, Schema, Step};
use crate::kinds::{Key, KindInfo};
use crate::state::load::Kept;

pub enum RecordEdit {
    /// At `path` from the record's top, as [`FieldEdit`](super::FieldEdit)
    /// makes one in a column.
    Field {
        kind: &'static str,
        path: &'static [&'static str],
        change: FieldChange,
    },
    Rewrite {
        kind: &'static str,
        rewrite: fn(&mut Value) -> Result<()>,
    },
    /// Removes each record whose text `field` starts with `prefix`.
    Discard {
        kind: &'static str,
        field: &'static str,
        prefix: &'static str,
    },
    /// Removes every record of a kind its schema no longer has.
    Retire { kind: &'static str },
    /// Reads the records of the kinds the upgrade migrated before it.
    Derive { kind: &'static str, derive: Derive },
}

/// Returns the key and JSON of each record it makes.
pub type Derive = fn(&Sources<'_>) -> Result<Vec<(Key, serde_json::Value)>>;

pub struct Sources<'a> {
    records: &'a BTreeMap<String, BTreeMap<Key, Vec<u8>>>,
}

impl<'a> Sources<'a> {
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn of(records: &'a BTreeMap<String, BTreeMap<Key, Vec<u8>>>) -> Self {
        Self { records }
    }

    /// In key order.
    pub fn records(&self, kind: &str) -> Result<Vec<serde_json::Value>> {
        let Some(records) = self.records.get(kind) else {
            return Ok(Vec::new());
        };
        (records.iter())
            .map(|(key, body)| {
                rmp_serde::from_slice(body).with_context(|| format!("decode {kind} {key}"))
            })
            .collect()
    }
}

impl RecordEdit {
    fn kind(&self) -> &'static str {
        match self {
            Self::Field { kind, .. }
            | Self::Rewrite { kind, .. }
            | Self::Discard { kind, .. }
            | Self::Retire { kind }
            | Self::Derive { kind, .. } => kind,
        }
    }

    fn discards(&self, record: &Value) -> bool {
        match self {
            Self::Discard { field, prefix, .. } => {
                (record[*field].as_str()).is_some_and(|text| text.starts_with(prefix))
            }
            Self::Retire { .. } => true,
            Self::Field { .. } | Self::Rewrite { .. } | Self::Derive { .. } => false,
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
            Self::Discard { .. } | Self::Retire { .. } | Self::Derive { .. } => Ok(()),
        }
    }
}

/// Records stay MessagePack values until every edit ran, before any code
/// decodes them into their types. A kind the snapshot lacks takes all of its
/// edits. Returns whether any edit ran. A kind's derivations run once every
/// kind's other edits did, so they read the others' records in this build's
/// shapes, and those of a retired kind before they go.
pub(crate) fn migrate(kept: &mut Kept, kinds: &[&'static dyn KindInfo]) -> Result<bool> {
    let mut migrated = false;
    let mut derivations = Vec::new();
    let mut listed = BTreeSet::new();
    for info in kinds {
        ensure!(
            listed.insert(info.name()),
            "record kind {} is listed twice, which would make its edits twice",
            info.name()
        );
        let after = kept.versions.get(info.name()).copied();
        let edits = edits_after(info.schema(), info.name(), after);
        if edits.is_empty() {
            continue;
        }
        derivations.extend(edits.iter().filter_map(|edit| match edit {
            RecordEdit::Derive { kind, derive } => Some((*kind, *derive)),
            _ => None,
        }));
        if let Some(records) = kept.records.get_mut(info.name()) {
            migrate_records(records, &edits).with_context(|| format!("migrate {}", info.name()))?;
        }
        migrated = true;
    }
    derive_all(&mut kept.records, &derivations)?;
    migrated |= drop_retired(kept, kinds);
    Ok(migrated)
}

/// This build has no kind to migrate them by. Returns whether any were kept.
fn drop_retired(kept: &mut Kept, kinds: &[&'static dyn KindInfo]) -> bool {
    let mut dropped = false;
    let retired = (kinds.iter())
        .flat_map(|info| info.schema().migrations)
        .filter_map(|(_, _, step)| match step {
            Some(Step::Records(edits)) => Some(edits.iter()),
            _ => None,
        })
        .flatten()
        .filter(|edit| matches!(edit, RecordEdit::Retire { .. }))
        .map(RecordEdit::kind);
    for kind in retired.filter(|kind| !kinds.iter().any(|info| info.name() == *kind)) {
        dropped |= kept.records.remove(kind).is_some();
    }
    dropped
}

fn derive_all(
    records: &mut BTreeMap<String, BTreeMap<Key, Vec<u8>>>,
    derivations: &[(&'static str, Derive)],
) -> Result<()> {
    for (kind, derive) in derivations {
        let sources = Sources { records };
        let derived = derive(&sources).with_context(|| format!("derive {kind}"))?;
        let made = records.entry((*kind).to_owned()).or_default();
        for (key, record) in derived {
            let body =
                rmp_serde::to_vec_named(&record).with_context(|| format!("encode {kind} {key}"))?;
            made.insert(key, body);
        }
    }
    Ok(())
}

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
    let mut discarded = Vec::new();
    'records: for (key, body) in records.iter_mut() {
        let mut record = rmpv::decode::read_value(&mut body.as_slice())
            .with_context(|| format!("decode {key}"))?;
        for edit in edits {
            if edit.discards(&record) {
                discarded.push(key.clone());
                continue 'records;
            }
            edit.make(&mut record)
                .with_context(|| format!("edit {key}"))?;
        }
        let mut edited = Vec::new();
        rmpv::encode::write_value(&mut edited, &record)?;
        *body = edited;
    }
    for key in &discarded {
        records.remove(key);
    }
    Ok(())
}

impl FieldChange {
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
            Self::Remove(member) => {
                let Some(found) = at(object, name) else {
                    return Ok(());
                };
                match &mut object[found].1 {
                    Value::Array(items) => items.retain(|item| item.as_str() != Some(member)),
                    value if value.as_str() == Some(member) => {
                        object.remove(found);
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }
}

/// As the store packs a record.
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

/// One for each item an [`EACH`] step passes through.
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
