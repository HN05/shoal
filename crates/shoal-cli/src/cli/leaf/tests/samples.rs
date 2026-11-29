//! Samples of what commands print, written as the JSON each prints, which
//! together take every part of its schema.
use serde_json::Value;

pub(super) mod approvals;
pub(super) mod caffeinate;
pub(super) mod config;
pub(super) mod configured;
pub(super) mod daemon;
pub(super) mod environment;
pub(super) mod events;
pub(super) mod forge;
pub(super) mod hub;
pub(super) mod log;
pub(super) mod outcomes;
pub(super) mod repositories;
pub(super) mod skill;

const SPACE: &str = "8399cf16-eaf4-4b70-8fa5-d29d48557f96";
const OTHER_SPACE: &str = "5bb0dedb-b9bf-41c0-9ceb-c03b635e0bca";
const REPOSITORY: &str = "00eafea7-b7de-49a0-8a62-de4a346b4466";
const COMMIT: &str = "4083579493ce993013b9bfcee66789b25d020efb";
const OTHER_COMMIT: &str = "d023b987c29aee113b7b41b57045b1afe248c43f";

/// `base` with each of `fields` in place of its own.
fn with(mut base: Value, fields: Value) -> Value {
    if let (Some(base), Value::Object(fields)) = (base.as_object_mut(), fields) {
        base.extend(fields);
    }
    base
}

/// `base` without `keys`.
fn without(mut base: Value, keys: &[&str]) -> Value {
    if let Some(base) = base.as_object_mut() {
        for key in keys {
            base.remove(*key);
        }
    }
    base
}
