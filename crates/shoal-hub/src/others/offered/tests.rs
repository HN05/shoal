use shoal_protocol::{change_log::Sequence, subscriptions::records::RecordKind};

use super::*;
use crate::{
    replica::tests::{laptop, repository},
    space_outlines::tests::{self as samples, workspace},
};

fn holding(names: &[&str]) -> OtherRecords {
    let mut records = Replica::default();
    let members = names.iter().map(|name| repository(name, name));
    let _ = records.replace(Some(&laptop()), Sequence::new(1), members, &Every);
    OtherRecords {
        records,
        outlines: Arc::default(),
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

/// What each machine holds of the space `fix`, named after the machine:
/// a record or an outline, and how current it is.
fn telling(machines: &[(&str, bool, Option<Freshness>)]) -> OtherRecords {
    let mut told = OtherRecords::default();
    let mut outlines = BTreeMap::new();
    for (name, record, freshness) in machines {
        let machine = MemberId::from((*name).to_owned());
        let member = workspace("fix", name);
        if *record {
            let _ = (told.records).replace(Some(&machine), Sequence::new(1), [member], &Every);
        } else {
            let mut outline = samples::outlines().remove(0).space;
            outline.id = SpaceId::from("fix");
            outlines.insert(machine.clone(), vec![outline]);
        }
        told.machines.insert(machine, *freshness);
    }
    told.outlines = Arc::new(outlines);
    told
}

#[test]
fn a_space_that_several_machines_tell_of_is_listed_once_from_the_most_current_one() {
    let stale = |seconds| {
        Some(Freshness::Stale {
            last_current: UnixTime::from_seconds(seconds),
        })
    };
    let current = Some(Freshness::Current);
    let cases = [
        ([("a", true, stale(1)), ("b", true, current)], "b", true),
        ([("a", true, stale(2)), ("b", true, stale(1))], "a", true),
        ([("a", false, stale(1)), ("b", false, stale(2))], "b", false),
        ([("a", true, stale(1)), ("b", false, stale(2))], "a", true),
        ([("a", false, stale(2)), ("b", true, current)], "b", true),
    ];
    for (machines, holder, record) in cases {
        let records = telling(&machines);
        let spaces: Vec<OtherSpace<'_>> = records.spaces().collect();
        let [space] = spaces.as_slice() else {
            panic!("{machines:?} listed {spaces:?}");
        };
        let told = matches!(space.copy, SpaceCopy::Record(_));
        assert_eq!(
            (space.machine.as_str(), told),
            (holder, record),
            "{machines:?}"
        );
    }
}

#[tokio::test]
async fn a_step_that_only_drops_outlines_reaches_readers() {
    let offered = Offered::default();
    offered.offer_whole(telling(&[("a", false, Some(Freshness::Current))]));
    let (_, mut changes) = offered.follow().await;

    let mut without = telling(&[("a", false, Some(Freshness::Current))]);
    without.outlines = Arc::default();
    offered.offer(without, &[]);

    let change = changes.try_recv().unwrap();
    assert!(change.changes.is_empty());
    assert_eq!(change.records.spaces().count(), 0);
}
