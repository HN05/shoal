//! Migration 436: every machine records the system space below space 0.
use super::*;

#[test]
fn the_system_space_is_recorded_hidden_below_space_0_without_a_number() -> Result<()> {
    let db = migrated()?;
    assert_eq!(
        rows(&db, "spaces")?,
        [
            r#"('00000000-0000-0000-0000-000000000000', NULL, 0, NULL, NULL, NULL, 0, '{"name":"user","mode":"root","created_at":0,"hidden":true}', NULL)"#,
            r#"('00000000-0000-0000-0000-000000000001', NULL, NULL, NULL, NULL, NULL, 0, '{"name":"system","mode":"system","created_at":0,"hidden":true}', NULL)"#,
        ]
    );
    assert_eq!(
        rows(&db, "space_parents")?,
        [
            r#"('00000000-0000-0000-0000-000000000001', '00000000-0000-0000-0000-000000000000', '{}')"#
        ]
    );
    Ok(())
}
