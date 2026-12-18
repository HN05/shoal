use std::collections::HashSet;

use jsonschema::{Draft, Registry};

use super::*;
use crate::declaration::{Declaration, Visit};

/// The OpenRPC 1.4 meta-schema, vendored unchanged from open-rpc/spec at
/// 876aa30e (`spec/1.4/schema.json`, Apache-2.0, see `LICENSE.md`), and the
/// JSON Schema meta-schema it refers to, from json-schema-tools/meta-schema
/// at 3f340ae9 (`src/schema.json`, Apache-2.0).
const OPENRPC_META_SCHEMA: &str = include_str!("openrpc-1.4.json");
const JSON_SCHEMA_META_SCHEMA: &str = include_str!("json-schema-tools.json");

/// Each meta-schema names its dialect by a URL no validator knows, though
/// both are Draft 7.
fn as_draft7(text: &str) -> Value {
    let mut schema: Value = serde_json::from_str(text).unwrap();
    schema["$schema"] = "http://json-schema.org/draft-07/schema#".into();
    schema
}

fn violations(document: &Value) -> Vec<String> {
    let json_schema = as_draft7(JSON_SCHEMA_META_SCHEMA);
    let registry = (Registry::new().add("https://meta.json-schema.tools", json_schema.clone()))
        .and_then(|registry| registry.add("https://meta.json-schema.tools/", json_schema))
        .and_then(|registry| registry.prepare())
        .unwrap();
    let validator = jsonschema::options()
        .with_draft(Draft::Draft7)
        .with_registry(&registry)
        .build(&as_draft7(OPENRPC_META_SCHEMA))
        .unwrap();
    (validator.iter_errors(document))
        .map(|error| format!("{error} at {}", error.instance_path()))
        .collect()
}

#[test]
fn the_document_follows_the_openrpc_meta_schema() {
    let document = document();

    let violations = violations(&document);

    assert!(violations.is_empty(), "{violations:#?}");
}

#[test]
fn the_document_names_the_public_protocol() {
    let document = document();

    assert_eq!(document["openrpc"], OPENRPC_VERSION);
    assert_eq!(document["info"]["version"], PROTOCOL);
}

#[test]
fn the_committed_document_is_the_text_of_the_declarations() {
    // This build orders serde_json's maps as inserted, as the `shoal`
    // binary's does.
    let committed = include_str!("../../openrpc.json");

    assert!(
        text() == committed,
        "crates/shoal-rpc/openrpc.json is stale: run `shoal run generate`"
    );
}

#[derive(Default)]
struct Names(Vec<&'static str>);

impl Visit for Names {
    fn declared<M: Declaration>(&mut self) {
        self.0.push(M::NAME);
    }
}

#[test]
fn the_document_describes_every_declared_method() {
    let mut names = Names::default();
    crate::methods::each(&mut names);
    let document = document();

    let described: Vec<&str> = (document["methods"].as_array().unwrap().iter())
        .map(|method| method["name"].as_str().unwrap())
        .collect();

    assert_eq!(described, names.0);
}

#[test]
fn every_method_takes_named_params_and_carries_its_metadata() {
    let document = document();
    let notifications: HashSet<&str> = (document["x-shoal-notifications"].as_array().unwrap())
        .iter()
        .map(|notification| notification["name"].as_str().unwrap())
        .collect();
    for method in document["methods"].as_array().unwrap() {
        let name = method["name"].as_str().unwrap();
        let params: HashSet<&str> = (method["params"].as_array().unwrap().iter())
            .map(|param| param["name"].as_str().unwrap())
            .collect();

        assert_eq!(method["paramStructure"], "by-name", "{name}");
        assert!(
            matches!(method["x-shoal-effect"].as_str(), Some("read" | "write")),
            "{name}"
        );
        if let Some(target) = method.get("x-shoal-target") {
            assert!(
                params.contains(target.as_str().unwrap()),
                "{name} targets {target}"
            );
        }
        if let Some(client) = method.get("x-shoal-client") {
            assert!(
                client.as_str().unwrap().starts_with("shoal_client::"),
                "{name}"
            );
        }
        if let Some(notification) = method.get("x-shoal-notification") {
            assert!(
                notifications.contains(notification.as_str().unwrap()),
                "{name}"
            );
        }
        assert_eq!(method["errors"][0]["code"], codes::SHOAL_FAILURE, "{name}");
    }
}

#[test]
fn every_reference_names_a_component() {
    let document = document();
    let schemas = document["components"]["schemas"].as_object().unwrap();
    let text = document.to_string();

    let missing: Vec<&str> = (text.split("\"$ref\":\"").skip(1))
        .filter_map(|rest| rest.split('"').next())
        .filter(|path| {
            let name = path.strip_prefix(crate::wire::DEFINITIONS_REF);
            !name.is_some_and(|name| schemas.contains_key(name))
        })
        .collect();

    assert!(missing.is_empty(), "{missing:?}");
}

#[test]
fn required_params_come_before_optional_ones() {
    let document = document();

    for method in document["methods"].as_array().unwrap() {
        let required: Vec<bool> = (method["params"].as_array().unwrap().iter())
            .map(|param| param["required"] == true)
            .collect();
        assert!(
            required.is_sorted_by(|first, second| first >= second),
            "{}: {required:?}",
            method["name"]
        );
    }
}
