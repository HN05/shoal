use shoal_protocol::subscriptions::{
    changes::Change,
    records::{RecordKey, RecordKind},
};

use super::*;

fn row(machine: &str, id: &str, removed_at: Option<i64>, sequence: i64) -> StoredRow {
    let key = RecordKey {
        kind: RecordKind::Thread,
        id: id.to_owned(),
    };
    let change = crate::kept_messages::keep(&Change::Remove(key.clone())).unwrap();
    StoredRow::kept(
        &MemberId::from(machine.to_owned()),
        key,
        change,
        removed_at.map(UnixTime::from_seconds),
        Sequence::new(sequence),
    )
}

#[test]
fn removals_older_than_a_day_expire_through_their_machine_s_highest_number() {
    let day = REMOVALS_KEPT.as_secs() as i64;
    let now = UnixTime::from_seconds(10 * day);
    let rows = [
        row("laptop", "old", Some(8 * day), 4),
        row("laptop", "older", Some(7 * day), 6),
        row("laptop", "recent", Some(10 * day - 1), 9),
        row("desk", "put", None, 2),
        row("desk", "old", Some(9 * day), 3),
    ];
    let expired = expired(&rows, now);
    let ids: Vec<(&str, &str)> = (expired.rows.iter())
        .map(|row| (row.machine.as_str(), row.id.as_str()))
        .collect();
    assert_eq!(
        ids,
        [("laptop", "old"), ("laptop", "older"), ("desk", "old")]
    );
    let through: Vec<(&str, i64)> = (expired.through.iter())
        .map(|(machine, through)| (machine.as_str(), through.get()))
        .collect();
    assert_eq!(through, [("desk", 3), ("laptop", 6)]);
}
