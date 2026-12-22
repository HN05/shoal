//! Small OpenRPC documents for the generators' tests.
use serde_json::{Value, json};

/// A document with the method `shoal/threads/post`, whose params are
/// `params`, the definitions `schemas` beside the failure's, and the
/// subscription notification.
pub fn document(params: Value, schemas: Value) -> String {
    let mut all = json!({
        "Failure": {
            "type": "object",
            "properties": {
                "code": {"type": "string", "enum": ["not_found", "protocol_mismatch"]},
                "details": {"type": "string"},
            },
            "required": ["code"],
        },
        "Update": {
            "oneOf": [
                {"type": "object", "properties": {
                    "kind": {"type": "string", "const": "changed"},
                    "record": {"$ref": "#/components/schemas/Record"},
                }, "required": ["kind", "record"]},
                {"type": "object", "properties": {
                    "kind": {"type": "string", "const": "ended"},
                    "failure": {"$ref": "#/components/schemas/Failure"},
                }, "required": ["kind", "failure"]},
            ],
        },
        "Record": {
            "oneOf": [
                {"type": "object", "properties": {
                    "kind": {"type": "string", "const": "space"},
                    "record": {"type": "string"},
                }, "required": ["kind", "record"]},
                {"type": "object", "properties": {
                    "kind": {"type": "string", "const": "thread"},
                    "record": {"type": "string"},
                }, "required": ["kind", "record"]},
            ],
        },
        "SubscriptionUpdate": {
            "type": "object",
            "properties": {
                "subscription": {"type": "string"},
                "update": {"$ref": "#/components/schemas/Update"},
            },
            "required": ["subscription", "update"],
        },
    });
    if let (Some(all), Value::Object(schemas)) = (all.as_object_mut(), schemas) {
        all.extend(schemas);
    }
    json!({
        "openrpc": "1.4.0",
        "info": {"title": "Shoal", "version": "0.3"},
        "methods": [
            {
                "name": "shoal/threads/post",
                "description": "Post in a thread.",
                "params": params,
                "result": {"name": "result", "schema": {"type": "null"}},
                "x-shoal-target": "thread",
                "x-shoal-effect": "write",
            },
            {
                "name": "shoal/subscriptions/subscribe",
                "params": [],
                "result": {"name": "result", "schema": {"type": "null"}},
                "x-shoal-notification": "shoal/subscriptions/update",
                "x-shoal-effect": "read",
            },
        ],
        "components": {"schemas": all},
        "x-shoal-notifications": [{
            "name": "shoal/subscriptions/update",
            "params": {"$ref": "#/components/schemas/SubscriptionUpdate"},
        }],
        "x-shoal-failure": {"code": 1, "data": {"$ref": "#/components/schemas/Failure"}},
    })
    .to_string()
}

/// The params `[thread, text]` of `shoal/threads/post`.
pub fn post_params() -> Value {
    json!([
        {"name": "thread", "schema": {"type": "string"}, "required": true},
        {"name": "text", "schema": {"type": "string"}, "required": true},
    ])
}

/// The package's directory, read at run time, as CI moves the built tests.
pub fn manifest_dir() -> std::path::PathBuf {
    std::env::var_os("CARGO_MANIFEST_DIR")
        .map(std::path::PathBuf::from)
        .expect("cargo sets CARGO_MANIFEST_DIR")
}

/// Install the Python package below `state` as shoal-core embeds it, without
/// the modules the CLI generates, and return the directory to import it
/// from. `shoal` is then a namespace package that holds `shoal.rpc`.
pub fn installed_python(state: &std::path::Path) -> std::path::PathBuf {
    let commands = shoal_core::python::CommandModules::default();
    shoal_core::python::install(state, &commands).unwrap();
    shoal_core::python::directory(state)
}

/// Serve a `shoal rpc` session, as the user of `daemon`, to each connection
/// on `socket`.
pub fn serve_sessions(daemon: &shoal_daemon::test_daemon::TestDaemon, socket: &std::path::Path) {
    let listener = tokio::net::UnixListener::bind(socket).unwrap();
    let connector = shoal_client::connection::Connector {
        paths: daemon.manager.paths.clone(),
        scope: None,
    };
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let (input, output) = stream.into_split();
            tokio::spawn(shoal_rpc::session::serve(
                connector.clone(),
                "0.0.0",
                shoal_rpc::session::Local::default(),
                input,
                output,
            ));
        }
    });
}
