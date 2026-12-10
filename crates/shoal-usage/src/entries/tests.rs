use anyhow::Result;
use shoal_store::log::{EntryClass, Query};
use shoal_time::UnixTime;

use super::*;
use crate::record::{Usage, tests::samples};

#[test]
fn records_append_as_usage_entries_of_their_space() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(&[&crate::SCHEMA])?;
    let tx = shoal_store::test_support::write(&mut db)?;
    let space = SpaceId::from("space");
    let made: Vec<Made> = (samples().into_iter().zip(100..))
        .map(|(usage, second)| Made {
            at: UnixTime::from_seconds(second),
            usage,
        })
        .collect();
    append(&tx, &space, &made)?;
    let usage = Query {
        class: Some(EntryClass::Usage),
        ..Query::after(Sequence::START, 10)
    };
    let mut read = Vec::new();
    for entry in log::entries(&tx, &usage)? {
        let body: Option<Usage> = entry.body.map(|body| body.decode()).transpose()?;
        read.push((entry.header.at, entry.header.space, body));
    }
    let expected: Vec<_> = (made.into_iter())
        .map(|made| (made.at, Some(space.clone()), Some(made.usage)))
        .collect();
    assert_eq!(read, expected);
    Ok(())
}
