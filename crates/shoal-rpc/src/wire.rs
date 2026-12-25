//! The public wire representation of the `shoal-protocol` types the methods
//! carry, where it differs from their serialization: 64-bit integers travel
//! as decimal strings, so Lua and JavaScript keep them exact, and an absent
//! optional field is left out rather than null.
//!
//! The schemas of the catalog are rewritten once into that representation.
//! Values then convert by walking them along their schema.
use serde_json::{Map, Value};

/// The prefix of a reference to a definition, where OpenRPC keeps them.
pub(crate) const DEFINITIONS_REF: &str = "#/components/schemas/";

/// Definitions whose integers stay JSON numbers, since their values lie
/// within the range every client reads exactly: Unix seconds.
const NUMERIC_DEFINITIONS: [&str; 1] = ["UnixTime"];

const WIDE_FORMATS: [&str; 2] = ["int64", "uint64"];

const DECIMAL_PATTERN: &str = "^-?[0-9]+$";

/// Keywords whose values are data rather than schemas.
const DATA_KEYWORDS: [&str; 4] = ["const", "enum", "default", "examples"];

/// The deepest chain of references and combinators a value's schema may
/// take at one position, which only a reference cycle exceeds.
const MAX_DEPTH: usize = 64;

pub fn publish_definitions(definitions: &mut Map<String, Value>) {
    for (name, schema) in definitions {
        if !NUMERIC_DEFINITIONS.contains(&name.as_str()) {
            publish_schema(schema);
        }
    }
}

/// Rewrite `schema` into the public representation.
pub fn publish_schema(schema: &mut Value) {
    match schema {
        Value::Object(object) => {
            if is_wide_integer(object) {
                into_decimal(object);
            }
            if let Some(Value::Object(properties)) = object.get_mut("properties") {
                let optional: Vec<String> = (properties.iter_mut())
                    .filter_map(|(name, property)| drop_null(property).then(|| name.clone()))
                    .collect();
                if let Some(Value::Array(required)) = object.get_mut("required") {
                    required.retain(|name| !optional.iter().any(|optional| name == optional));
                }
            }
            for (keyword, child) in object.iter_mut() {
                if !DATA_KEYWORDS.contains(&keyword.as_str()) {
                    publish_schema(child);
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(publish_schema),
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
    }
}

fn is_wide_integer(schema: &Map<String, Value>) -> bool {
    let format = schema.get("format").and_then(Value::as_str);
    format.is_some_and(|format| WIDE_FORMATS.contains(&format)) && admits(schema, "integer")
}

fn admits(schema: &Map<String, Value>, kind: &str) -> bool {
    match schema.get("type") {
        Some(Value::String(type_)) => type_ == kind,
        Some(Value::Array(types)) => types.iter().any(|type_| type_ == kind),
        _ => false,
    }
}

fn into_decimal(schema: &mut Map<String, Value>) {
    let type_ = match schema.remove("type") {
        Some(Value::Array(types)) => Value::Array(
            (types.into_iter())
                .map(|type_| match type_.as_str() {
                    Some("integer") => Value::from("string"),
                    _ => type_,
                })
                .collect(),
        ),
        _ => Value::from("string"),
    };
    schema.insert("type".into(), type_);
    schema.insert("pattern".into(), DECIMAL_PATTERN.into());
    schema.remove("minimum");
    schema.remove("maximum");
}

/// Take null out of what the property `schema` admits; whether it did.
fn drop_null(schema: &mut Value) -> bool {
    let Value::Object(object) = schema else {
        return false;
    };
    let mut dropped = false;
    if let Some(Value::Array(types)) = object.get_mut("type") {
        let before = types.len();
        types.retain(|type_| type_ != "null");
        dropped |= types.len() < before;
        if let [single] = types.as_slice() {
            let single = single.clone();
            object.insert("type".into(), single);
        }
    }
    if let Some(Value::Array(values)) = object.get_mut("enum") {
        values.retain(|value| !value.is_null());
    }
    for combinator in ["anyOf", "oneOf"] {
        let Some(Value::Array(members)) = object.get_mut(combinator) else {
            continue;
        };
        let before = members.len();
        members.retain(|member| member.get("type") != Some(&Value::from("null")));
        if members.len() == before {
            continue;
        }
        dropped = true;
        if members.len() == 1 {
            let member = members.remove(0);
            object.remove(combinator);
            object.insert("allOf".into(), Value::Array(vec![member]));
        }
    }
    dropped
}

/// The schemas a value's schema refers to, by the path `#/components/schemas/`.
pub struct Definitions<'a>(pub &'a Map<String, Value>);

#[derive(Clone, Copy)]
enum Direction {
    ToPublic,
    ToInternal,
}

impl Definitions<'_> {
    /// Convert `value`, as `schema` in its serialization describes it, into
    /// the public representation `schema` describes once published.
    pub fn to_public(&self, value: &mut Value, schema: &Value) {
        self.convert(value, &[schema], Direction::ToPublic);
    }

    /// Convert `value`, in the public representation `schema` describes,
    /// into the one its type deserializes. A decimal string that is no
    /// integer stays a string, for deserialization to refuse.
    pub fn to_internal(&self, value: &mut Value, schema: &Value) {
        self.convert(value, &[schema], Direction::ToInternal);
    }

    fn convert(&self, value: &mut Value, schemas: &[&Value], direction: Direction) {
        let mut candidates = Vec::new();
        for schema in schemas {
            self.collect(schema, value, &mut candidates, 0);
        }
        match value {
            Value::Number(number) if matches!(direction, Direction::ToPublic) => {
                if decimal(&candidates) {
                    *value = Value::String(number.to_string());
                }
            }
            Value::String(text) if matches!(direction, Direction::ToInternal) => {
                if decimal(&candidates)
                    && let Ok(number) = text.parse::<serde_json::Number>()
                    && (number.is_i64() || number.is_u64())
                {
                    *value = Value::Number(number);
                }
            }
            Value::Object(object) => self.convert_object(object, &candidates, direction),
            Value::Array(items) => {
                for (index, item) in items.iter_mut().enumerate() {
                    let children: Vec<&Value> = (candidates.iter())
                        .filter_map(|candidate| item_schema(candidate, index))
                        .collect();
                    self.convert(item, &children, direction);
                }
            }
            Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
        }
    }

    fn convert_object(
        &self,
        object: &mut Map<String, Value>,
        candidates: &[&Value],
        direction: Direction,
    ) {
        object.retain(|name, value| !(value.is_null() && optional(candidates, name)));
        for (name, value) in object.iter_mut() {
            let children: Vec<&Value> = (candidates.iter())
                .filter_map(|candidate| property_schema(candidate, name))
                .collect();
            self.convert(value, &children, direction);
        }
    }

    /// Add to `candidates` the schemas `schema` combines that may describe
    /// `value`: those of every branch a discriminator does not rule out.
    fn collect<'s>(
        &'s self,
        schema: &'s Value,
        value: &Value,
        candidates: &mut Vec<&'s Value>,
        depth: usize,
    ) {
        let Value::Object(object) = schema else {
            return;
        };
        if depth > MAX_DEPTH || discriminated_out(object, value) {
            return;
        }
        if let Some(target) =
            (object.get("$ref").and_then(Value::as_str)).and_then(|path| self.resolve(path))
        {
            self.collect(target, value, candidates, depth + 1);
        }
        candidates.push(schema);
        for combinator in ["allOf", "anyOf", "oneOf"] {
            if let Some(Value::Array(members)) = object.get(combinator) {
                for member in members {
                    self.collect(member, value, candidates, depth + 1);
                }
            }
        }
    }

    fn resolve(&self, path: &str) -> Option<&Value> {
        let name = path.strip_prefix(DEFINITIONS_REF)?;
        self.0.get(name)
    }
}

/// Whether one of the published `candidates` gives the position a decimal
/// string, and none a number.
fn decimal(candidates: &[&Value]) -> bool {
    let objects = candidates
        .iter()
        .filter_map(|candidate| candidate.as_object());
    let mut wide = false;
    for object in objects {
        let format = object.get("format").and_then(Value::as_str);
        let is_wide = format.is_some_and(|format| WIDE_FORMATS.contains(&format));
        if is_wide && admits(object, "string") {
            wide = true;
        } else if admits(object, "integer") || admits(object, "number") {
            return false;
        }
    }
    wide
}

/// Whether a property of `object` holds a constant that `value` lacks, so
/// the branch `object` describes is not the one `value` takes.
fn discriminated_out(object: &Map<String, Value>, value: &Value) -> bool {
    let (Some(Value::Object(properties)), Value::Object(fields)) =
        (object.get("properties"), value)
    else {
        return false;
    };
    properties.iter().any(|(name, property)| {
        let constant = match property.get("const") {
            Some(constant) => Some(constant),
            None => match property.get("enum") {
                Some(Value::Array(values)) if values.len() == 1 => values.first(),
                _ => None,
            },
        };
        constant.is_some_and(|constant| fields.get(name) != Some(constant))
    })
}

/// Whether `candidates` declare the property `name` and none requires it,
/// as publishing leaves a property that admits null.
fn optional(candidates: &[&Value], name: &str) -> bool {
    let declared = candidates.iter().any(|candidate| {
        (candidate.get("properties").and_then(Value::as_object))
            .is_some_and(|properties| properties.contains_key(name))
    });
    let required = candidates.iter().any(|candidate| {
        (candidate.get("required").and_then(Value::as_array))
            .is_some_and(|required| required.iter().any(|field| field == name))
    });
    declared && !required
}

fn property_schema<'s>(schema: &'s Value, name: &str) -> Option<&'s Value> {
    let declared = schema
        .get("properties")
        .and_then(|properties| properties.get(name));
    declared.or_else(|| {
        schema
            .get("additionalProperties")
            .filter(|schema| schema.is_object())
    })
}

fn item_schema(schema: &Value, index: usize) -> Option<&Value> {
    match schema.get("items")? {
        Value::Array(items) => items.get(index),
        items => Some(items),
    }
}

#[cfg(test)]
mod tests;
