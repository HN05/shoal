use quay_core::{Msg, effects::DaemonEffect};
use shoal_protocol::subscriptions::records::{LinkingSpace, OpenItem};

use super::*;

#[test]
fn every_sample_file_reads_as_the_protocols_records() {
    Sample::load().unwrap();
}

#[test]
fn a_session_follows_only_the_space_it_belongs_to() {
    let sample = Sample::load().unwrap();

    let own = sample.answer(DaemonEffect::FollowSession {
        space: sample.first_space(),
    });
    let other = sample.answer(DaemonEffect::FollowSession {
        space: "s9".to_owned().into(),
    });

    assert!(matches!(
        own.as_slice(),
        [Msg::SessionFollowed { .. }, Msg::SessionEvents { .. }]
    ));
    assert!(other.is_empty());
}

#[test]
fn open_items_come_only_for_their_repository() {
    let sample = Sample::load().unwrap();
    let records_for = |repository: &str| {
        let answers = sample.answer(DaemonEffect::FollowOpenItems {
            repository: repository.parse().unwrap(),
        });
        match answers.as_slice() {
            [
                Msg::Records {
                    update: Update::Snapshot { records, .. },
                    ..
                },
            ] => records.len(),
            other => panic!("expected one snapshot, got {other:?}"),
        }
    };

    assert!(records_for("r1") > 0);
    assert_eq!(records_for("r2"), 0);
}

#[test]
fn an_open_item_names_the_spaces_the_sample_links_it_to() {
    let sample = Sample::load().unwrap();
    let linking = |open: &OpenItem| -> Vec<LinkingSpace> {
        (sample.records.iter())
            .filter_map(|record| match record {
                Record::Link(link) if link.url == open.item.url => Some(LinkingSpace {
                    space_id: link.space_id.clone(),
                    relation: link.relation,
                }),
                _ => None,
            })
            .collect()
    };

    for record in &sample.open_items {
        if let Record::OpenItem(open) = record {
            assert_eq!(open.spaces, linking(open), "{}", open.item.title);
        }
    }
}
