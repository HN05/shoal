use super::*;

#[test]
fn copies_of_a_space_that_went_are_refused() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let tx = shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED)?;
    let copy = Copy {
        path: PathBuf::from("/files/gone/notes.md"),
        bytes: 5,
        title: None,
        session: None,
    };
    let recorded = record_all(
        &tx,
        &SpaceId::from("gone"),
        FileSource::Added,
        &Attacher::User,
        &[copy],
    );
    let error = format!("{:#}", recorded.unwrap_err());
    assert!(error.contains("no space gone"), "{error}");
    Ok(())
}
