use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{change_log::EntryClass, time::UnixTime};

use super::*;

/// A journal entry `sequence` of `space`.
fn entry(sequence: i64, space: Option<&str>) -> Entry {
    Entry {
        sequence: Sequence::new(sequence),
        at: UnixTime::from_seconds(1),
        class: EntryClass::Journal,
        kind: None,
        key: None,
        space: space.map(SpaceId::from),
        thread: None,
        dictionary: None,
        compressed: false,
        block: None,
        body: None,
    }
}

#[test]
fn a_space_selected_by_number_reads_on_by_the_id_its_entries_name() {
    let number = SpaceSelector::parse("3").unwrap();
    let mut entries = Entries::new(Sequence::START, Some(number), None);

    read_past(&mut entries.query, &entry(7, Some("worker")));

    assert_eq!(entries.cursor(), Sequence::new(7));
    assert_eq!(entries.space(), Some(&SpaceSelector::id(&"worker".into())));
}

#[test]
fn a_dump_of_every_space_stays_unfiltered() {
    let mut entries = Entries::new(Sequence::START, None, None);

    read_past(&mut entries.query, &entry(7, Some("worker")));

    assert_eq!(entries.space(), None);
}
