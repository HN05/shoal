use serde_json::json;

use super::*;
use crate::kept_messages::{aged, kept_by};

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
        cursor: Some(kept_by(release, &cursor)),
        last_current: UnixTime::from_seconds(5),
    };
    let outlined = StoredSource {
        cursor: None,
        ..source("tablet", None)
    };
    vec![
        source("laptop", Some("1.0.0")),
        source("desk", None),
        outlined,
    ]
}

/// Make every stored record and cursor that of an earlier release, as an
/// update leaves them.
pub(crate) fn age(tx: &Write<'_>) {
    let state = tx.state();
    for source in super::sources(&state) {
        for record in of(&state, &source.machine) {
            let member = aged(&record.member);
            put_record(
                tx,
                StoredRecord {
                    member,
                    ..record.clone()
                },
            );
        }
        let cursor = source.cursor.as_ref().map(aged);
        put_source(
            tx,
            StoredSource {
                cursor,
                ..source.clone()
            },
        );
    }
}
