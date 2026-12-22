//! The OpenRPC description of the public methods, which `shoal rpc --schema`
//! prints and bindings are generated from. Standard fields carry what
//! OpenRPC expresses; `x-shoal-*` extensions carry the rest. The repository
//! commits it as `crates/shoal-bindings/openrpc.json`.
use serde_json::{Map, Value, json};

use crate::{
    PROTOCOL,
    catalog::{Catalog, MethodEntry, NotificationEntry},
    messages::codes,
};

/// The OpenRPC specification the document follows, whose schemas are JSON
/// Schema Draft 7.
pub const OPENRPC_VERSION: &str = "1.4.0";

/// The committed document's path below the repository's root.
pub const COMMITTED_PATH: &str = "crates/shoal-bindings/openrpc.json";

/// The document's text, byte for byte as the repository commits it.
pub fn text() -> String {
    let document = sorted(document());
    let mut text = serde_json::to_string_pretty(&document).expect("JSON values serialize");
    text.push('\n');
    text
}

/// `value` with each object's keys in order, which serde_json keeps only
/// where no crate of the build enables its `preserve_order` feature.
fn sorted(value: Value) -> Value {
    match value {
        Value::Object(object) => {
            let mut entries: Vec<(String, Value)> = object.into_iter().collect();
            entries.sort_by(|(first, _), (second, _)| first.cmp(second));
            let sorted = entries.into_iter().map(|(key, value)| (key, sorted(value)));
            Value::Object(sorted.collect())
        }
        Value::Array(items) => Value::Array(items.into_iter().map(sorted).collect()),
        other => other,
    }
}

/// The description of the public methods.
pub fn document() -> Value {
    let catalog = Catalog::build();
    let methods: Vec<Value> = catalog
        .methods
        .iter()
        .map(|method| describe(method, &catalog))
        .collect();
    let notifications: Vec<Value> = (catalog.notifications.iter()).map(notification).collect();
    json!({
        "openrpc": OPENRPC_VERSION,
        "info": {
            "title": "Shoal",
            "version": PROTOCOL,
            "description": "Shoal's public API. Send `shoal/initialize` with this \
                `version` as `protocol` before any other request.",
        },
        "methods": methods,
        "components": { "schemas": catalog.definitions },
        "x-shoal-notifications": notifications,
        "x-shoal-failure": {
            "code": codes::SHOAL_FAILURE,
            "data": catalog.failure,
        },
    })
}

fn describe(method: &MethodEntry, catalog: &Catalog) -> Value {
    let mut described = Map::new();
    described.insert("name".into(), method.name.into());
    if let Some(description) = &method.description {
        described.insert("description".into(), description.as_str().into());
    }
    described.insert("paramStructure".into(), "by-name".into());
    described.insert("params".into(), Value::Array(params(&method.params)));
    let result = json!({ "name": "result", "schema": method.result });
    described.insert("result".into(), result);
    let failure = json!({ "code": codes::SHOAL_FAILURE, "message": "Shoal failure" });
    described.insert("errors".into(), Value::Array(vec![failure]));
    let errors: Vec<String> = method.errors.iter().map(ToString::to_string).collect();
    described.insert(
        "x-shoal-errors".into(),
        json!({ "codes": errors, "data": catalog.failure }),
    );
    if let Some(client) = method.client {
        described.insert("x-shoal-client".into(), client.into());
    }
    described.insert("x-shoal-effect".into(), json!(method.effect));
    if let Some(target) = method.target {
        described.insert("x-shoal-target".into(), target.into());
    }
    if let Some(notification) = method.notification {
        described.insert("x-shoal-notification".into(), notification.into());
    }
    Value::Object(described)
}

/// The content descriptor of each named parameter `params`, an object
/// schema, declares, the required ones first, as OpenRPC requires, each
/// group by name: serde_json orders `properties` by name only where no
/// crate of the build enables its `preserve_order` feature.
fn params(params: &Value) -> Vec<Value> {
    let required: Vec<&str> = (params.get("required").and_then(Value::as_array))
        .map(|required| required.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let Some(Value::Object(properties)) = params.get("properties") else {
        return Vec::new();
    };
    let described = properties.iter().map(|(name, schema)| {
        let mut descriptor = Map::new();
        descriptor.insert("name".into(), name.as_str().into());
        if let Some(description) = schema.get("description") {
            descriptor.insert("description".into(), description.clone());
        }
        descriptor.insert("schema".into(), schema.clone());
        descriptor.insert("required".into(), required.contains(&name.as_str()).into());
        Value::Object(descriptor)
    });
    let mut described: Vec<Value> = described.collect();
    described.sort_by(|first, second| first["name"].as_str().cmp(&second["name"].as_str()));
    let (mut described, optional): (Vec<Value>, Vec<Value>) =
        (described.into_iter()).partition(|descriptor| descriptor["required"] == true);
    described.extend(optional);
    described
}

fn notification(notification: &NotificationEntry) -> Value {
    json!({ "name": notification.name, "params": notification.params })
}

#[cfg(test)]
mod tests;
