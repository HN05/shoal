//! A schema that validates a value against any of its subschemas, by the
//! JSON pointer of where it lies in the schema.
use std::{
    cell::RefCell,
    collections::{HashMap, hash_map::Entry},
};

use anyhow::{Context, Result, bail};
use jsonschema::{Draft, Registry, Validator};
use serde_json::{Value, json};

/// Where the schema is registered, so that a subschema's `$ref`s resolve
/// against the whole schema.
const BASE: &str = "https://pins.shoal.invalid/schema.json";

pub(super) struct Shape {
    schema: Value,
    registry: Registry<'static>,
    validators: RefCell<HashMap<String, Validator>>,
}

impl Shape {
    pub(super) fn new(schema: &Value) -> Result<Self> {
        let registry = Registry::new()
            .add(BASE, schema.clone())
            .and_then(|registry| registry.prepare())
            .context("register the schema")?;
        Ok(Self {
            schema: schema.clone(),
            registry,
            validators: RefCell::default(),
        })
    }

    pub(super) fn root(&self) -> &Value {
        &self.schema
    }

    /// The subschema a `$ref` of the schema names, with where it lies.
    pub(super) fn resolve<'a>(&'a self, reference: &'a str) -> Option<(&'a str, &'a Value)> {
        let pointer = reference.strip_prefix('#')?;
        Some((reference, self.schema.pointer(pointer)?))
    }

    /// Check that every sample matches the whole schema.
    pub(super) fn matched_by(&self, samples: &[Value]) -> Result<()> {
        self.with_validator("#", |validator| {
            for (index, sample) in samples.iter().enumerate() {
                if let Err(error) = validator.validate(sample) {
                    bail!(
                        "sample {index} does not match the schema at `{}`: {error}",
                        error.instance_path()
                    );
                }
            }
            Ok(())
        })?
    }

    /// Whether `value` matches the subschema at `at`, a pointer such as
    /// `#/$defs/State/oneOf/1`.
    pub(super) fn matches(&self, at: &str, value: &Value) -> Result<bool> {
        self.with_validator(at, |validator| validator.is_valid(value))
    }

    fn with_validator<R>(&self, at: &str, use_it: impl FnOnce(&Validator) -> R) -> Result<R> {
        let mut validators = self.validators.borrow_mut();
        let validator = match validators.entry(at.to_owned()) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => entry.insert(
                jsonschema::options()
                    .with_draft(Draft::Draft202012)
                    .with_registry(&self.registry)
                    .build(&json!({ "$ref": format!("{BASE}{at}") }))
                    .with_context(|| format!("build a validator of `{at}`"))?,
            ),
        };
        Ok(use_it(validator))
    }
}
