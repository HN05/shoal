//! The published schemas of every declared method, which both the session
//! and the OpenRPC description read.
use std::collections::HashMap;

use schemars::{JsonSchema, Schema, SchemaGenerator, generate::SchemaSettings};
use serde_json::{Map, Value};
use shoal_protocol::protocol::ErrorCode;

use crate::{
    declaration::{Declaration, Effect, Visit},
    failures::Failure,
    wire::{self, DEFINITIONS_REF, Definitions},
};

const DEFINITIONS_PATH: &str = "/components/schemas";

/// The suffix of an input type's definition whose shape differs from the
/// same type's output, such as one with a field it reads as optional.
const INPUT_SUFFIX: &str = "Input";

pub struct MethodEntry {
    pub name: &'static str,
    pub client: Option<&'static str>,
    pub effect: Effect,
    pub target: Option<&'static str>,
    pub errors: &'static [ErrorCode],
    pub notification: Option<&'static str>,
    pub description: Option<String>,
    /// The object schema of its named parameters.
    pub params: Value,
    pub result: Value,
}

pub struct NotificationEntry {
    pub name: &'static str,
    pub params: Value,
}

pub struct Catalog {
    pub methods: Vec<MethodEntry>,
    pub notifications: Vec<NotificationEntry>,
    /// The schema of a failure's `error.data`.
    pub failure: Value,
    pub definitions: Map<String, Value>,
}

impl Catalog {
    pub fn build() -> Self {
        let mut builder = Builder::default();
        crate::methods::each(&mut builder);
        builder.finish()
    }

    pub fn method(&self, name: &str) -> Option<&MethodEntry> {
        self.methods.iter().find(|method| method.name == name)
    }

    pub fn notification(&self, name: &str) -> Option<&NotificationEntry> {
        (self.notifications.iter()).find(|notification| notification.name == name)
    }

    pub fn definitions(&self) -> Definitions<'_> {
        Definitions(&self.definitions)
    }
}

struct Builder {
    /// Parameters, in the shape they deserialize from.
    inputs: SchemaGenerator,
    /// Results, notifications and failures, in the shape they serialize to.
    outputs: SchemaGenerator,
    methods: Vec<MethodEntry>,
    notifications: Vec<NotificationEntry>,
}

impl Default for Builder {
    fn default() -> Self {
        let settings = |contract: fn(SchemaSettings) -> SchemaSettings| {
            let mut settings = contract(SchemaSettings::draft07());
            settings.definitions_path = DEFINITIONS_PATH.into();
            settings.meta_schema = None;
            SchemaGenerator::new(settings)
        };
        Self {
            inputs: settings(SchemaSettings::for_deserialize),
            outputs: settings(SchemaSettings::for_serialize),
            methods: Vec::new(),
            notifications: Vec::new(),
        }
    }
}

impl Visit for Builder {
    fn declared<M: Declaration>(&mut self) {
        let mut params = self.inputs.root_schema_for::<M>().to_value();
        let description = params.as_object_mut().and_then(|params| {
            for keyword in ["components", "title", "$schema"] {
                params.remove(keyword);
            }
            params.remove("description")
        });
        let notification = M::NOTIFICATION.map(|notification| {
            if self.notification(notification.name).is_none() {
                let params = output(&mut self.outputs, notification.params);
                let name = notification.name;
                self.notifications.push(NotificationEntry { name, params });
            }
            notification.name
        });
        self.methods.push(MethodEntry {
            name: M::NAME,
            client: M::CLIENT,
            effect: M::EFFECT,
            target: M::TARGET,
            errors: M::ERRORS,
            notification,
            description: description.and_then(|text| text.as_str().map(str::to_owned)),
            params,
            result: output(&mut self.outputs, schema_of::<M::Result>),
        });
    }
}

impl Builder {
    fn notification(&self, name: &str) -> Option<&NotificationEntry> {
        (self.notifications.iter()).find(|notification| notification.name == name)
    }

    fn finish(mut self) -> Catalog {
        let failure = output(&mut self.outputs, schema_of::<Failure>);
        let mut definitions = self.outputs.take_definitions(true);
        let inputs = self.inputs.take_definitions(true);
        let renamed = merge_inputs(&mut definitions, inputs);
        wire::publish_definitions(&mut definitions);
        for method in &mut self.methods {
            rename_refs(&mut method.params, &renamed);
            wire::publish_schema(&mut method.params);
            wire::publish_schema(&mut method.result);
        }
        let mut failure = failure;
        wire::publish_schema(&mut failure);
        for notification in &mut self.notifications {
            wire::publish_schema(&mut notification.params);
        }
        Catalog {
            methods: self.methods,
            notifications: self.notifications,
            failure,
            definitions,
        }
    }
}

fn schema_of<T: JsonSchema>(generator: &mut SchemaGenerator) -> Schema {
    generator.subschema_for::<T>()
}

/// The schema `schema` generates, as the generator's transforms leave it.
fn output(generator: &mut SchemaGenerator, schema: fn(&mut SchemaGenerator) -> Schema) -> Value {
    let mut schema = schema(generator);
    for transform in generator.transforms_mut() {
        transform.transform(&mut schema);
    }
    schema.to_value()
}

/// Add the input definitions to `definitions`, renaming each that differs
/// from the output definition of its name or refers to one renamed; the
/// names it changed.
fn merge_inputs(
    definitions: &mut Map<String, Value>,
    inputs: Map<String, Value>,
) -> HashMap<String, String> {
    let mut renaming: Vec<&String> = (inputs.iter())
        .filter(|(name, schema)| {
            definitions
                .get(*name)
                .is_some_and(|output| output != *schema)
        })
        .map(|(name, _)| name)
        .collect();
    loop {
        let referring: Vec<&String> = (inputs.iter())
            .filter(|(name, schema)| {
                definitions.contains_key(*name)
                    && !renaming.contains(name)
                    && renaming.iter().any(|renamed| refers_to(schema, renamed))
            })
            .map(|(name, _)| name)
            .collect();
        if referring.is_empty() {
            break;
        }
        renaming.extend(referring);
    }
    let renamed: HashMap<String, String> = (renaming.into_iter())
        .map(|name| (name.clone(), format!("{name}{INPUT_SUFFIX}")))
        .collect();
    for (name, mut schema) in inputs {
        rename_refs(&mut schema, &renamed);
        let name = renamed.get(&name).cloned().unwrap_or(name);
        assert!(
            definitions
                .get(&name)
                .is_none_or(|existing| *existing == schema),
            "two types define the schema {name}"
        );
        definitions.insert(name, schema);
    }
    renamed
}

fn refers_to(schema: &Value, name: &str) -> bool {
    match schema {
        Value::Object(object) => {
            let path = object.get("$ref").and_then(Value::as_str);
            path.and_then(|path| path.strip_prefix(DEFINITIONS_REF)) == Some(name)
                || object.values().any(|child| refers_to(child, name))
        }
        Value::Array(items) => items.iter().any(|item| refers_to(item, name)),
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => false,
    }
}

fn rename_refs(schema: &mut Value, renamed: &HashMap<String, String>) {
    match schema {
        Value::Object(object) => {
            if let Some(Value::String(path)) = object.get_mut("$ref")
                && let Some(name) = path.strip_prefix(DEFINITIONS_REF)
                && let Some(new) = renamed.get(name)
            {
                *path = format!("{DEFINITIONS_REF}{new}");
            }
            for child in object.values_mut() {
                rename_refs(child, renamed);
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|item| rename_refs(item, renamed)),
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
    }
}

#[cfg(test)]
mod tests;
