use super::StoredPort;

/// Ports as their records keep them, which take every part of their shape.
pub(super) fn ports() -> Vec<StoredPort> {
    let ports = serde_json::json!([
        {"workspace_id": "work", "name": "web", "port": 4000, "env_var": "SHOAL_PORT_WEB",
            "reason": "Serve the API"},
        {"workspace_id": "work", "name": "db", "port": 4001, "env_var": "DB_PORT"},
    ]);
    serde_json::from_value(ports).unwrap()
}
