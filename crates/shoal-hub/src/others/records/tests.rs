use serde_json::json;

use super::*;
use crate::kept_messages::kept_by;

fn laptop() -> MemberId {
    MemberId::from("laptop".to_owned())
}

pub(crate) fn records() -> Vec<StoredRecord> {
    let member = json!({"record": {"kind": "alert", "record": {"id": 4}}, "spaces": []});
    let record = |id: &str, release| StoredRecord {
        machine: laptop(),
        kind: "alert".into(),
        id: id.into(),
        member: kept_by(release, &member),
    };
    vec![record("4", Some("1.0.0")), record("5", None)]
}

pub(crate) fn sources() -> Vec<StoredSource> {
    let cursor = json!({"machine": "laptop", "log": "hub-log", "sequence": 9});
    let source = |machine: &str, release| StoredSource {
        machine: MemberId::from(machine.to_owned()),
        cursor: kept_by(release, &cursor),
        last_current: UnixTime::from_seconds(5),
    };
    vec![source("laptop", Some("1.0.0")), source("desk", None)]
}
