use std::collections::HashSet;

use serde_json::{Value, json};

use super::*;
use crate::{catalog::Catalog, declaration::Declaration};

/// Each method's name and whether the session dispatches it.
#[derive(Default)]
struct Names(Vec<(&'static str, bool)>);

impl Visit for Names {
    fn declared<M: Declaration>(&mut self) {
        self.0.push((M::NAME, false));
    }

    fn method<M: crate::declaration::Method>(&mut self) {
        self.0.push((M::NAME, true));
    }
}

fn names() -> Vec<(&'static str, bool)> {
    let mut names = Names::default();
    each(&mut names);
    names.0
}

#[test]
fn method_names_are_unique() {
    let names = names();
    let unique: HashSet<_> = names.iter().map(|(name, _)| name).collect();

    assert_eq!(unique.len(), names.len(), "{names:?}");
}

#[test]
fn method_names_follow_subject_and_operation() {
    for (name, dispatched) in names() {
        let parts: Vec<&str> = name.split('/').collect();
        let snake_case = |part: &str| {
            !part.is_empty() && part.chars().all(|c| c.is_ascii_lowercase() || c == '_')
        };
        let shaped = match parts.as_slice() {
            ["shoal", "initialize"] => !dispatched,
            ["shoal", subject, operation] => snake_case(subject) && snake_case(operation),
            _ => false,
        };

        assert!(shaped, "{name}");
    }
}

/// What each method's parameters type accepts, as its published schema
/// says: no parameters when it requires none, and no unknown parameter.
#[derive(Default)]
struct Params(Vec<String>);

impl Visit for Params {
    fn declared<M: Declaration>(&mut self) {
        let catalog = Catalog::build();
        let schema = &catalog.method(M::NAME).unwrap().params;
        let required = schema
            .get("required")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let properties = schema["properties"]
            .as_object()
            .cloned()
            .unwrap_or_default();
        let empty = serde_json::from_value::<M>(json!({}));
        match (&empty, required.first()) {
            (Ok(_), None) => {}
            (Err(error), Some(field)) if error.to_string().contains(field.as_str().unwrap()) => {}
            _ => self.0.push(format!(
                "{}: {{}} gives {:?}, requires {required:?}",
                M::NAME,
                empty.err()
            )),
        }
        if properties.contains_key("unknown")
            || serde_json::from_value::<M>(json!({"unknown": 1})).is_ok()
        {
            self.0
                .push(format!("{} accepts an unknown parameter", M::NAME));
        }
    }
}

#[test]
fn published_params_agree_with_what_each_method_accepts() {
    let mut params = Params::default();

    each(&mut params);

    assert!(params.0.is_empty(), "{:#?}", params.0);
}
