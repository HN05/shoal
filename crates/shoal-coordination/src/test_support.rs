use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::item_numbers::ItemNumber;
use shoal_store::{Read, Write};

/// Make the thread numbered `number` the space `space`'s, numbered and
/// opened there, as when its number names another record.
pub fn give_thread(tx: &Write<'_>, number: ItemNumber, space: &SpaceId) -> Result<()> {
    crate::threads::give_to(tx, number, space)
}

/// Record an open question numbered `number` that the space `space`
/// opened and holds; its record ID.
pub fn thread(tx: &Write<'_>, space: &SpaceId, number: ItemNumber) -> Result<i64> {
    crate::threads::seed(tx, space, space, number)
}

/// Record an open question numbered `number` that the space `opener`
/// opened and asked in, which waits for the space `holder`; its record ID.
pub fn waiting_thread(
    tx: &Write<'_>,
    opener: &SpaceId,
    holder: &SpaceId,
    number: ItemNumber,
) -> Result<i64> {
    let thread = crate::threads::seed(tx, opener, holder, number)?;
    crate::threads::seed_post(tx, thread, opener)?;
    Ok(thread)
}

/// The number each thread numbered in the space `space` has, none for an
/// unnumbered one, by the thread's record ID.
pub fn thread_numbers(read: &Read<'_>, space: &SpaceId) -> Result<Vec<Option<u32>>> {
    crate::threads::numbers_of_space(read, space)
}

/// Record an open question in the space `space`, numbered 1 there, with
/// one post of its; the post's record ID.
pub fn post(tx: &Write<'_>, space: &SpaceId) -> Result<i64> {
    let number = ItemNumber {
        space: 1.into(),
        item: 1,
    };
    let thread = thread(tx, space, number)?;
    crate::threads::seed_post(tx, thread, space)
}
