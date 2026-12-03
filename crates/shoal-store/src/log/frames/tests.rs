use super::*;
use crate::{log::EntryClass, log::dictionaries, test_support};

/// Text that each class's dictionary shrinks.
fn text(of: &str) -> Vec<u8> {
    (0..40)
        .map(|line| format!("line {line} of the {of} record\n"))
        .collect::<String>()
        .into_bytes()
}

#[test]
fn a_thread_compresses_against_each_dictionary_with_its_own_context() -> Result<()> {
    let db = test_support::migrated()?;
    let journal = dictionaries::current(EntryClass::Journal).unwrap();
    let edits = dictionaries::current(EntryClass::Edit).unwrap();
    let frames = [
        (journal, text("first")),
        (edits, text("second")),
        (journal, text("third")),
    ];

    for (dictionary, data) in frames {
        let frame = dictionary.compress(&data)?;
        let prepared = dictionaries::prepared(&db, dictionary.id)?;
        assert_eq!(decompress(&frame, Some(prepared), data.len())?, data);
    }
    Ok(())
}

#[test]
fn a_frame_decompresses_without_a_dictionary_after_one_with() -> Result<()> {
    let db = test_support::migrated()?;
    let journal = dictionaries::current(EntryClass::Journal).unwrap();
    let data = text("plain");
    let with = journal.compress(&data)?;
    decompress(
        &with,
        Some(dictionaries::prepared(&db, journal.id)?),
        data.len(),
    )?;

    let without = zstd::bulk::compress(&data, 3)?;
    assert_eq!(decompress(&without, None, data.len())?, data);
    Ok(())
}

#[test]
fn a_frame_that_claims_more_than_its_limit_is_refused() -> Result<()> {
    let data = text("large");
    let frame = zstd::bulk::compress(&data, 3)?;

    let refused = decompress(&frame, None, data.len() - 1).unwrap_err();
    assert!(refused.to_string().contains("claims"), "{refused:#}");
    Ok(())
}
