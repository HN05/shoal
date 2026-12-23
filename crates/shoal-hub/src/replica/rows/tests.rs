use serde_json::json;

use super::*;
use crate::kept_messages::kept_by;

fn laptop() -> MemberId {
    MemberId::from("laptop".to_owned())
}

pub(super) fn rows() -> Vec<StoredRow> {
    let put = json!({"put": {"record": {"kind": "alert", "record": {"id": 4}}, "spaces": []}});
    let removal = json!({"remove": {"kind": "thread", "id": "7"}});
    vec![
        StoredRow {
            machine: laptop(),
            kind: "alert".into(),
            id: "4".into(),
            change: kept_by(Some("1.0.0"), &put),
            removed_at: None,
            sequence: Sequence::new(3),
        },
        StoredRow {
            machine: laptop(),
            kind: "thread".into(),
            id: "7".into(),
            change: kept_by(None, &removal),
            removed_at: Some(UnixTime::from_seconds(1)),
            sequence: Sequence::new(4),
        },
    ]
}

pub(super) fn sources() -> Vec<StoredSource> {
    let cursor = json!({"machine": "laptop", "log": "view", "sequence": 9});
    vec![
        StoredSource {
            machine: laptop(),
            pushed: Some(kept_by(Some("1.0.0"), &cursor)),
            expired_through: Sequence::new(2),
            current_at: Some(UnixTime::from_seconds(5)),
        },
        StoredSource {
            machine: MemberId::from("desk".to_owned()),
            pushed: None,
            expired_through: Sequence::START,
            current_at: None,
        },
        StoredSource {
            machine: MemberId::from("phone".to_owned()),
            pushed: Some(kept_by(None, &cursor)),
            expired_through: Sequence::START,
            current_at: None,
        },
    ]
}

pub(super) fn logs() -> Vec<StoredLog> {
    vec![StoredLog {
        log: serde_json::from_value(json!("hub-log")).unwrap(),
        release: "1.0.0".to_owned(),
        through: Sequence::new(4),
    }]
}

#[test]
fn a_row_names_its_record_by_kind_and_id_whichever_release_sent_it() {
    let row = &rows()[1];
    let key = row.record_key().unwrap();
    assert_eq!(
        (key.kind, key.id.as_str()),
        (
            shoal_protocol::subscriptions::records::RecordKind::Thread,
            "7"
        )
    );
}
