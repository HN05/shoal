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
