use super::*;

pub(super) fn made_for() -> Vec<StoredMadeFor> {
    serde_json::from_value(serde_json::json!([{"ref": "v1.0"}, {"pr": 7}])).unwrap()
}
