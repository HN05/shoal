//! Whether samples together take every part of a schema: each value an
//! `enum` lists, each branch of a `oneOf` or `anyOf`, and each optional
//! property both present and absent. A golden file of samples pins only the
//! parts they take.
use std::{
    collections::{BTreeSet, HashSet},
    fmt,
};

use anyhow::{Result, ensure};
use serde_json::{Map, Value};

use super::shape::Shape;

/// Check that `samples` take every part of `shape`'s schema, naming those
/// none takes.
pub(super) fn check(shape: &Shape, samples: &[Value]) -> Result<()> {
    let mut parts = Parts::default();
    parts.collect(shape, "#", shape.root());
    let mut taken = Taken {
        shape,
        parts: HashSet::new(),
    };
    for sample in samples {
        taken.walk("#", shape.root(), sample)?;
    }
    let missing: Vec<_> = (parts.parts.iter())
        .filter(|part| !taken.parts.contains(*part))
        .map(|part| format!("  {part}"))
        .collect();
    ensure!(
        missing.is_empty(),
        "no sample takes these parts of the schema:\n{}",
        missing.join("\n")
    );
    Ok(())
}

/// A part of the schema that some sample must take, at the JSON pointer of
/// where it lies; a part reached through a `$ref` lies at the reference, so
/// samples cover a type once wherever it appears.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum Part {
    /// A value an `enum` lists, as JSON text.
    Value { at: String, value: String },
    /// A branch of a `oneOf` or `anyOf`, with what tells it apart.
    Branch { at: String, label: String },
    /// An optional property, given.
    Present { at: String, property: String },
    /// An optional property, left out.
    Absent { at: String, property: String },
}

impl fmt::Display for Part {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Value { at, value } => write!(f, "{at}: the value {value}"),
            Self::Branch { at, label } => write!(f, "{at}: the branch {label}"),
            Self::Present { at, property } => write!(f, "{at}: `{property}` present"),
            Self::Absent { at, property } => write!(f, "{at}: `{property}` absent"),
        }
    }
}

/// Every part of a schema, from walking it.
#[derive(Default)]
struct Parts {
    parts: BTreeSet<Part>,
    /// The `$ref`s already walked, which a recursive type reaches again.
    references: HashSet<String>,
}

impl Parts {
    fn collect(&mut self, shape: &Shape, at: &str, schema: &Value) {
        let Some(schema) = schema.as_object() else {
            return;
        };
        if let Some((at, target)) = reference(shape, schema)
            && self.references.insert(at.to_owned())
        {
            self.collect(shape, at, target);
        }
        if let Some(values) = listed(schema) {
            self.parts.extend(values.iter().map(|value| Part::Value {
                at: at.to_owned(),
                value: value.to_string(),
            }));
        }
        for (at, branch) in branches(at, schema) {
            if !admits_only_null(branch) {
                self.parts.insert(branch_part(&at, branch));
            }
            self.collect(shape, &at, branch);
        }
        for (at, all) in all_of(at, schema) {
            self.collect(shape, &at, all);
        }
        if let Some(properties) = properties(schema) {
            let required = required(schema);
            for (property, subschema) in properties {
                if !required.contains(property.as_str()) {
                    self.parts.extend(optional(at, property));
                }
                self.collect(shape, &property_at(at, property), subschema);
            }
        }
        for (at, subschema) in contained(at, schema) {
            self.collect(shape, &at, subschema);
        }
    }
}

/// The parts that samples take, from walking each through the schema.
struct Taken<'a> {
    shape: &'a Shape,
    parts: HashSet<Part>,
}

impl Taken<'_> {
    fn walk(&mut self, at: &str, schema: &Value, value: &Value) -> Result<()> {
        let Some(schema) = schema.as_object() else {
            return Ok(());
        };
        if let Some((at, target)) = reference(self.shape, schema) {
            self.walk(at, target, value)?;
        }
        if listed(schema).is_some() {
            self.parts.insert(Part::Value {
                at: at.to_owned(),
                value: value.to_string(),
            });
        }
        for (at, branch) in branches(at, schema) {
            if self.shape.matches(&at, value)? {
                self.parts.insert(branch_part(&at, branch));
                self.walk(&at, branch, value)?;
            }
        }
        for (at, all) in all_of(at, schema) {
            self.walk(&at, all, value)?;
        }
        if let (Some(properties), Some(object)) = (properties(schema), value.as_object()) {
            for (property, subschema) in properties {
                let [present, absent] = optional(at, property);
                match object.get(property) {
                    Some(given) => {
                        self.parts.insert(present);
                        self.walk(&property_at(at, property), subschema, given)?;
                    }
                    None => {
                        self.parts.insert(absent);
                        // An absent property reads as its default, which a
                        // field serde leaves out at its default never writes.
                        if let Some(default) = subschema.get("default") {
                            self.walk(&property_at(at, property), subschema, default)?;
                        }
                    }
                }
            }
        }
        for (at, subschema, contained) in contained_values(at, schema, value) {
            self.walk(&at, subschema, contained)?;
        }
        Ok(())
    }
}

/// The subschema `schema`'s `$ref` names, with where it lies.
fn reference<'a>(shape: &'a Shape, schema: &'a Map<String, Value>) -> Option<(&'a str, &'a Value)> {
    shape.resolve(schema.get("$ref")?.as_str()?)
}

/// The values of `schema`'s `enum`, when it lists a choice of them.
fn listed(schema: &Map<String, Value>) -> Option<&Vec<Value>> {
    schema
        .get("enum")?
        .as_array()
        .filter(|values| values.len() > 1)
}

/// The branches of `schema`'s `oneOf` and `anyOf`, each with where it lies.
fn branches<'a>(at: &str, schema: &'a Map<String, Value>) -> Vec<(String, &'a Value)> {
    ["oneOf", "anyOf"]
        .into_iter()
        .flat_map(|keyword| indexed(at, schema, keyword))
        .collect()
}

fn all_of<'a>(at: &str, schema: &'a Map<String, Value>) -> Vec<(String, &'a Value)> {
    indexed(at, schema, "allOf")
}

fn indexed<'a>(
    at: &str,
    schema: &'a Map<String, Value>,
    keyword: &str,
) -> Vec<(String, &'a Value)> {
    let subschemas = schema.get(keyword).and_then(Value::as_array);
    (subschemas.into_iter().flatten().enumerate())
        .map(|(index, subschema)| (format!("{at}/{keyword}/{index}"), subschema))
        .collect()
}

fn branch_part(at: &str, branch: &Value) -> Part {
    Part::Branch {
        at: at.to_owned(),
        label: label(branch),
    }
}

/// What tells `branch` apart from its siblings, as a reader finds it: the
/// type it refers to, its tag's value, the properties it requires, or its
/// type.
fn label(branch: &Value) -> String {
    if let Some(reference) = branch.get("$ref").and_then(Value::as_str) {
        return reference.to_owned();
    }
    let properties = branch.get("properties").and_then(Value::as_object);
    let tag = (properties.into_iter().flatten())
        .find_map(|(name, schema)| Some(format!("{name} = {}", schema.get("const")?)));
    if let Some(tag) = tag {
        return tag;
    }
    let required: Vec<_> = (branch.get("required").and_then(Value::as_array))
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|name| format!("`{name}`"))
        .collect();
    if !required.is_empty() {
        return format!("with {}", required.join(", "));
    }
    match branch.get("type") {
        Some(kind) => format!("of type {kind}"),
        None => branch.to_string(),
    }
}

/// Whether a branch only lets `null` through, as the one an `Option` adds:
/// whether a value is null is no variant samples must take.
fn admits_only_null(branch: &Value) -> bool {
    branch.get("type").and_then(Value::as_str) == Some("null")
}

fn properties(schema: &Map<String, Value>) -> Option<&Map<String, Value>> {
    schema.get("properties")?.as_object()
}

fn required(schema: &Map<String, Value>) -> HashSet<&str> {
    let required = schema.get("required").and_then(Value::as_array);
    (required.into_iter().flatten())
        .filter_map(Value::as_str)
        .collect()
}

/// The parts an optional property at `at` adds: present, then absent.
fn optional(at: &str, property: &str) -> [Part; 2] {
    let (at, property) = (at.to_owned(), property.to_owned());
    [
        Part::Present {
            at: at.clone(),
            property: property.clone(),
        },
        Part::Absent { at, property },
    ]
}

fn property_at(at: &str, property: &str) -> String {
    format!(
        "{at}/properties/{}",
        property.replace('~', "~0").replace('/', "~1")
    )
}

/// The subschemas of what `schema` contains: its array's items and its map's
/// values beyond the named properties.
fn contained<'a>(at: &str, schema: &'a Map<String, Value>) -> Vec<(String, &'a Value)> {
    let prefix = indexed(at, schema, "prefixItems");
    let single = ["items", "additionalProperties"]
        .into_iter()
        .filter_map(|keyword| Some((format!("{at}/{keyword}"), schema.get(keyword)?)));
    prefix.into_iter().chain(single).collect()
}

/// Each value `value` contains, with the subschema of `schema` it is checked
/// against and where that lies.
fn contained_values<'a>(
    at: &str,
    schema: &'a Map<String, Value>,
    value: &'a Value,
) -> Vec<(String, &'a Value, &'a Value)> {
    let mut found = Vec::new();
    if let Some(items) = value.as_array() {
        let prefix = indexed(at, schema, "prefixItems");
        for (index, item) in items.iter().enumerate() {
            if let Some((at, subschema)) = prefix.get(index) {
                found.push((at.clone(), *subschema, item));
            } else if let Some(subschema) = schema.get("items") {
                found.push((format!("{at}/items"), subschema, item));
            }
        }
    }
    if let (Some(object), Some(subschema)) = (value.as_object(), schema.get("additionalProperties"))
    {
        let named = properties(schema);
        for (key, item) in object {
            if !named.is_some_and(|named| named.contains_key(key)) {
                found.push((format!("{at}/additionalProperties"), subschema, item));
            }
        }
    }
    found
}
