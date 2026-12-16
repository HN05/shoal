use serde_json::json;

use super::*;

fn walk<'a>(schema: &'a Value, found: &mut Vec<&'a Value>) {
    match schema {
        Value::Object(object) => {
            found.push(schema);
            object.values().for_each(|child| walk(child, found));
        }
        Value::Array(items) => items.iter().for_each(|item| walk(item, found)),
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
    }
}

fn every_schema(catalog: &Catalog) -> Vec<(String, &Value)> {
    let mut schemas: Vec<(String, &Value)> = Vec::new();
    for (name, definition) in &catalog.definitions {
        schemas.push((name.clone(), definition));
    }
    for method in &catalog.methods {
        schemas.push((format!("{} params", method.name), &method.params));
        schemas.push((format!("{} result", method.name), &method.result));
    }
    for notification in &catalog.notifications {
        schemas.push((notification.name.into(), &notification.params));
    }
    schemas.push(("failure".into(), &catalog.failure));
    schemas
}

#[test]
fn every_reference_names_a_definition() {
    let catalog = Catalog::build();
    for (owner, schema) in every_schema(&catalog) {
        let mut found = Vec::new();
        walk(schema, &mut found);
        for path in found
            .iter()
            .filter_map(|schema| schema.get("$ref")?.as_str())
        {
            let name = path.strip_prefix(DEFINITIONS_REF);

            assert!(
                name.is_some_and(|name| catalog.definitions.contains_key(name)),
                "{owner} refers to {path}"
            );
        }
    }
}

#[test]
fn only_timestamps_keep_64_bit_integers() {
    let catalog = Catalog::build();
    for (owner, schema) in every_schema(&catalog) {
        if owner == "UnixTime" {
            continue;
        }
        let mut found = Vec::new();
        walk(schema, &mut found);
        for schema in found {
            let format = schema.get("format").and_then(Value::as_str);
            let integer = schema.get("type") == Some(&json!("integer"));

            assert!(
                !(integer && matches!(format, Some("int64" | "uint64"))),
                "{owner} has the integer {schema}"
            );
        }
    }
}

#[test]
fn every_method_takes_an_object_of_named_params() {
    let catalog = Catalog::build();
    for method in &catalog.methods {
        assert_eq!(method.params["type"], json!("object"), "{}", method.name);
        assert!(
            method.description.is_some(),
            "{} has no description",
            method.name
        );
    }
}

#[test]
fn renames_input_definitions_that_differ_and_those_referring_to_them() {
    let mut definitions = json!({
        "Lines": { "required": ["start", "end"] },
        "CodeRef": { "properties": { "lines": { "$ref": "#/components/schemas/Lines" } } },
        "Same": { "type": "string" },
    })
    .as_object()
    .unwrap()
    .clone();
    let inputs = json!({
        "Lines": { "required": ["start"] },
        "CodeRef": { "properties": { "lines": { "$ref": "#/components/schemas/Lines" } } },
        "Same": { "type": "string" },
        "Opening": { "properties": { "code": { "$ref": "#/components/schemas/CodeRef" } } },
    })
    .as_object()
    .unwrap()
    .clone();

    let renamed = merge_inputs(&mut definitions, inputs);

    let mut names: Vec<&String> = definitions.keys().collect();
    names.sort();
    assert_eq!(
        names,
        [
            "CodeRef",
            "CodeRefInput",
            "Lines",
            "LinesInput",
            "Opening",
            "Same"
        ]
    );
    assert_eq!(renamed.len(), 2);
    assert_eq!(
        definitions["CodeRefInput"]["properties"]["lines"]["$ref"],
        json!("#/components/schemas/LinesInput")
    );
    assert_eq!(
        definitions["Opening"]["properties"]["code"]["$ref"],
        json!("#/components/schemas/CodeRefInput")
    );
}
