use shoal_forge_types::conventions::labels::history::LabelAddition;
use shoal_protocol::time::UnixTime;

use super::{QueuedPr, in_queue_order};

fn added(number: u64, login: &str, second: i64) -> (u64, Option<LabelAddition>) {
    let at = UnixTime::from_seconds(second);
    let login = login.to_owned();
    (number, Some(LabelAddition { login, at }))
}

#[test]
fn only_the_users_labels_queue_prs_in_the_order_they_were_added() {
    let additions = vec![
        added(4, "kim", 12),
        added(5, "Kim", 11),
        added(6, "claude-dev", 10),
        (8, None),
        added(7, "kim", 11),
    ];
    let numbers: Vec<u64> = (in_queue_order(additions, "kim").iter())
        .map(|pr: &QueuedPr| pr.number)
        .collect();
    assert_eq!(numbers, [5, 7, 4]);
}
