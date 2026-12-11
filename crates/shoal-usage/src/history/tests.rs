use anyhow::Result;
use shoal_time::UnixTime;

use super::*;
use crate::{
    entries::{Made, append},
    record::tests::samples,
};

fn made(response: Option<&str>) -> Made {
    Made {
        at: UnixTime::from_seconds(100),
        usage: crate::record::Usage {
            response: response.map(str::to_owned),
            ..samples()[0].clone()
        },
    }
}

#[test]
fn a_space_counts_the_responses_its_usage_names() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(&[&crate::SCHEMA])?;
    let tx = shoal_store::test_support::write(&mut db)?;
    let (space, other) = (SpaceId::from("space"), SpaceId::from("other"));
    append(
        &tx,
        &space,
        &[made(Some("msg_1")), made(None), made(Some("msg_2"))],
    )?;
    append(&tx, &other, &[made(Some("msg_3"))])?;
    assert_eq!(responses(&tx, &space)?, ["msg_1", "msg_2"]);
    Ok(())
}

#[test]
fn a_space_counts_responses_past_one_read() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(&[&crate::SCHEMA])?;
    let tx = shoal_store::test_support::write(&mut db)?;
    let space = SpaceId::from("space");
    let count = PAGE as usize + 1;
    let made: Vec<Made> = (0..count)
        .map(|index| made(Some(&format!("msg_{index}"))))
        .collect();
    append(&tx, &space, &made)?;
    assert_eq!(responses(&tx, &space)?.len(), count);
    Ok(())
}

fn turn_of(turn: u32) -> Made {
    Made {
        at: UnixTime::from_seconds(100),
        usage: crate::record::Usage {
            turn: Some(turn),
            ..samples()[0].clone()
        },
    }
}

#[test]
fn the_newest_records_of_a_space_come_oldest_first() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(&[&crate::SCHEMA])?;
    let tx = shoal_store::test_support::write(&mut db)?;
    let (space, other) = (SpaceId::from("space"), SpaceId::from("other"));
    append(&tx, &space, &[turn_of(1), turn_of(2)])?;
    append(&tx, &other, &[turn_of(3)])?;
    let turns: Vec<_> = (newest(&tx, &space)?.into_iter())
        .map(|record| record.usage.turn)
        .collect();
    assert_eq!(turns, [Some(1), Some(2)]);
    Ok(())
}

#[test]
fn records_after_an_entry_leave_out_those_before_it() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(&[&crate::SCHEMA])?;
    let tx = shoal_store::test_support::write(&mut db)?;
    let space = SpaceId::from("space");
    let sequences = append(&tx, &space, &[turn_of(1), turn_of(2), turn_of(3)])?;
    let turns: Vec<_> = (after(&tx, &space, sequences[0], |_| false)?.into_iter())
        .map(|record| record.usage.turn)
        .collect();
    assert_eq!(turns, [Some(2), Some(3)]);
    Ok(())
}

#[test]
fn records_after_an_entry_stop_at_the_page_that_is_enough() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(&[&crate::SCHEMA])?;
    let tx = shoal_store::test_support::write(&mut db)?;
    let space = SpaceId::from("space");
    let made: Vec<Made> = (0..2 * PAGE).map(turn_of).collect();
    append(&tx, &space, &made)?;
    let read = after(&tx, &space, Sequence::START, |records| !records.is_empty())?;
    assert_eq!(read.len(), PAGE as usize);
    Ok(())
}
