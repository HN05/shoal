use super::*;

pub(super) fn numbers() -> Vec<ThreadNumber> {
    serde_json::from_value(serde_json::json!([
        {"id": 1, "space_number": 3, "number": 1},
        {"id": 2, "number": 2},
    ]))
    .unwrap()
}
