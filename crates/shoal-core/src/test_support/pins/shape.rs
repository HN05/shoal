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
            registry,
            validators: RefCell::default(),
        })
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
