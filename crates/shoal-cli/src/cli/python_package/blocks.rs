//! Which named types of the pinned schemas are one Python type. Each schema
//! names its types on its own, so one name can stand for several shapes
//! across schemas, and one shape can take a number suffix in one schema
//! only. Types of one base name and one shape, through the types they
//! refer to, become one Python type.
use std::collections::{BTreeSet, HashMap};

use anyhow::{Context as _, Result};
use serde_json::{Map, Value};

use super::py::TYPING;

/// A named type: a schema's def, or its root where that names a type.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct Named {
    pub(super) schema: usize,
    pub(super) def: Option<String>,
}

pub(super) struct Blocks {
    block: HashMap<Named, usize>,
    /// Each block's Python name, with the first type it holds.
    names: Vec<(String, Named)>,
}

impl Blocks {
    pub(super) fn of(schemas: &[Value]) -> Result<Self> {
        let named = named_types(schemas);
        let mut block = initial_blocks(&named);
        loop {
            let refined = refined(schemas, &named, &block)?;
            let count =
                |blocks: &HashMap<Named, usize>| blocks.values().collect::<BTreeSet<_>>().len();
            let done = count(&refined) == count(&block);
            block = refined;
            if done {
                break;
            }
        }
        let names = block_names(&named, &block);
        Ok(Self { block, names })
    }

    /// Each block once, by its Python name, with the first type it holds.
    pub(super) fn each(&self) -> Vec<(&str, &Named)> {
        let mut each: Vec<(&str, &Named)> = (self.names.iter())
            .map(|(name, named)| (name.as_str(), named))
            .collect();
        each.sort_by_key(|(name, _)| *name);
        each
    }

    /// The Python name of what `reference` names in schema `schema`.
    pub(super) fn referenced(&self, schema: usize, reference: &str) -> Result<&str> {
        let def = def_name(reference)?;
        self.name_of(&Named {
            schema,
            def: Some(def.to_owned()),
        })
        .with_context(|| format!("no type {reference}"))
    }

    pub(super) fn root(&self, schema: usize) -> Option<&str> {
        self.name_of(&Named { schema, def: None })
    }

    fn name_of(&self, named: &Named) -> Option<&str> {
        self.block
            .get(named)
            .map(|block| self.names[*block].0.as_str())
    }
}

pub(super) fn def_name(reference: &str) -> Result<&str> {
    reference
        .strip_prefix("#/$defs/")
        .with_context(|| format!("{reference} names no def"))
}

/// Each schema's defs, and its root where it is a type of its own, with the
/// base name each starts from.
fn named_types(schemas: &[Value]) -> Vec<(Named, String)> {
    let mut named = Vec::new();
    for (index, schema) in schemas.iter().enumerate() {
        if let Some(title) = root_title(schema) {
            named.push((
                Named {
                    schema: index,
                    def: None,
                },
                title,
            ));
        }
        let defs = schema.get("$defs").and_then(Value::as_object);
        for name in defs.into_iter().flat_map(Map::keys) {
            named.push((
                Named {
                    schema: index,
                    def: Some(name.clone()),
                },
                name.trim_end_matches(|c: char| c.is_ascii_digit())
                    .to_owned(),
            ));
        }
    }
    named
}

/// The name of a root that is a type of its own: an object, or a choice
/// between several types. Another root, such as a list or a nullable type,
/// is an expression over the types it holds.
fn root_title(schema: &Value) -> Option<String> {
    let title = schema.get("title")?.as_str()?;
    let object = schema.get("properties").is_some() || schema.get("type") == Some(&"object".into());
    let choices = ["oneOf", "anyOf"].iter().any(|key| {
        let branches = schema.get(*key).and_then(Value::as_array);
        let types = branches
            .into_iter()
            .flatten()
            .filter(|branch| !is_null(branch));
        types.count() > 1
    });
    (object || choices).then(|| title.to_owned())
}

pub(super) fn is_null(schema: &Value) -> bool {
    schema.get("type") == Some(&"null".into())
}

fn initial_blocks(named: &[(Named, String)]) -> HashMap<Named, usize> {
    let mut bases: Vec<&str> = Vec::new();
    let mut block = HashMap::new();
    for (named, base) in named {
        let index = bases
            .iter()
            .position(|seen| seen == base)
            .unwrap_or_else(|| {
                bases.push(base);
                bases.len() - 1
            });
        block.insert(named.clone(), index);
    }
    block
}

/// Split each block by the shape of its types, where each reference stands
/// for its type's block.
fn refined(
    schemas: &[Value],
    named: &[(Named, String)],
    block: &HashMap<Named, usize>,
) -> Result<HashMap<Named, usize>> {
    let mut keys: Vec<(usize, String)> = Vec::new();
    let mut refined = HashMap::new();
    for (each, _) in named {
        let schema = &schemas[each.schema];
        let value = match &each.def {
            Some(def) => &schema["$defs"][def],
            None => schema,
        };
        let shape = shape(value, each.schema, block)?.to_string();
        let key = (block[each], shape);
        let index = keys
            .iter()
            .position(|seen| *seen == key)
            .unwrap_or_else(|| {
                keys.push(key);
                keys.len() - 1
            });
        refined.insert(each.clone(), index);
    }
    Ok(refined)
}

fn shape(value: &Value, schema: usize, block: &HashMap<Named, usize>) -> Result<Value> {
    Ok(match value {
        Value::Object(entries) => {
            let mut shaped = Map::new();
            for (key, value) in entries {
                let value = match (key.as_str(), value) {
                    ("$defs" | "$schema" | "title", _) => continue,
                    ("$ref", Value::String(reference)) => {
                        let named = Named {
                            schema,
                            def: Some(def_name(reference)?.to_owned()),
                        };
                        let index = block
                            .get(&named)
                            .with_context(|| format!("no type {reference}"))?;
                        Value::from(format!("@{index}"))
                    }
                    _ => shape(value, schema, block)?,
                };
                shaped.insert(key.clone(), value);
            }
            Value::Object(shaped)
        }
        Value::Array(items) => Value::Array(
            (items.iter())
                .map(|item| shape(item, schema, block))
                .collect::<Result<_>>()?,
        ),
        other => other.clone(),
    })
}

/// Each block's Python name: its base name, with a number when another
/// block, or a name Python reserves, took it first.
fn block_names(named: &[(Named, String)], block: &HashMap<Named, usize>) -> Vec<(String, Named)> {
    let count = block.values().max().map_or(0, |max| max + 1);
    let mut names: Vec<Option<(String, Named)>> = vec![None; count];
    let mut taken = reserved();
    for (each, base) in named {
        names[block[each]].get_or_insert_with(|| (unique(base, &mut taken), each.clone()));
    }
    names.into_iter().flatten().collect()
}

/// The names the types module defines besides its types.
pub(super) fn reserved() -> BTreeSet<String> {
    (TYPING
        .iter()
        .chain(&["_runtime", "annotations", "dataclass"]))
    .map(ToString::to_string)
    .collect()
}

pub(super) fn unique(base: &str, taken: &mut BTreeSet<String>) -> String {
    let name = std::iter::once(base.to_owned())
        .chain((2..).map(|number| format!("{base}{number}")))
        .find(|name| !taken.contains(name))
        .unwrap_or_default();
    taken.insert(name.clone());
    name
}
