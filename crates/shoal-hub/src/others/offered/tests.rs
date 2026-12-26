use shoal_protocol::{change_log::Sequence, subscriptions::records::RecordKind};

use super::*;
use crate::replica::tests::{laptop, repository};

fn holding(names: &[&str]) -> OtherRecords {
    let mut records = Replica::default();
    let members = names.iter().map(|name| repository(name, name));
    let _ = records.replace(Some(&laptop()), Sequence::new(1), members, &Every);
    OtherRecords {
        records,
        machines: BTreeMap::from([(laptop(), Some(Freshness::Current))]),
    }
}

fn key(id: &str) -> RecordKey {
    RecordKey {
        kind: RecordKind::Repository,
        id: id.to_owned(),
    }
}

#[test]
fn a_reference_to_a_record_no_machine_sent_yet_has_no_copy() {
    let records = holding(&["app"]);
    let machines = |id: &str| -> Vec<MemberId> {
        let key = key(id);
        (records.copies(&key))
            .map(|(machine, _)| machine.clone())
            .collect()
    };
    assert_eq!(machines("app"), [laptop()]);
    assert!(machines("tool").is_empty());
}

#[tokio::test]
async fn a_step_that_changes_nothing_reaches_no_reader() {
    let offered = Offered::default();
    offered.offer_whole(holding(&["app"]));
    let (_, mut changes) = offered.follow().await;

    offered.offer(holding(&["app"]), &[]);
    offered.offer_whole(holding(&["app"]));
    assert!(changes.try_recv().is_err());

    offered.offer_whole(holding(&["tool"]));
    let change = changes.try_recv().unwrap();
    assert_eq!(change.changes.len(), 1);
    assert_eq!(change.changes[0].changes.len(), 2);
}
