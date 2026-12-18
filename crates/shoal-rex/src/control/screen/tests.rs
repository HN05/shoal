use serde_json::json;

use super::resolved_session;
use crate::SessionId;

#[test]
fn a_block_resolves_to_the_session_that_holds_it_until_it_closes() {
    let found = json!({"results": [{
        "query": "block:1",
        "status": "resolved",
        "target": {"kind": "session", "session_id": "session:2", "label": "work"},
    }]});
    assert_eq!(
        resolved_session(found).unwrap(),
        Some(SessionId::new("session:2"))
    );
    let closed = json!({"results": [{"query": "block:1", "status": "not_found", "reason": ""}]});
    assert_eq!(resolved_session(closed).unwrap(), None);
    let unknown = json!({"results": [{"query": "block:1", "status": "pending"}]});
    assert_eq!(resolved_session(unknown).unwrap(), None);
}
