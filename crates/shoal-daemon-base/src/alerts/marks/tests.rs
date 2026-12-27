use super::super::{Kept, Received};
use super::*;
use anyhow::Result;
use shoal_store::test_support::{migrated_with, write_with};

const USER: &str = SpaceId::ROOT;

/// Unread alerts that wake no agent: 1 and 2 to the space `a`, 3 to `b`,
/// and to the user 4 and 5 from `a`, then 6 from `b`, 4 and 6 carrying a
/// turn's final message.
fn alerts(tx: &Write<'_>) {
    Kept::seeded(1, "a", "one").seed(tx);
    Kept::seeded(2, "a", "two").seed(tx);
    Kept::seeded(3, "b", "three").seed(tx);
    let from = |id, space, message| Kept::seeded(id, USER, message).sent_by(space);
    from(4, "a", "four").carrying_final_message().seed(tx);
    from(5, "a", "five").seed(tx);
    from(6, "b", "six").carrying_final_message().seed(tx);
}

/// The alerts `marked` picks.
fn marked(tx: &Write<'_>, marked: impl Fn(&Received<'_>) -> bool) -> Vec<i64> {
    let state = tx.state();
    let picked = receipts::every(&state)
        .into_iter()
        .filter(|kept| marked(kept));
    picked.map(|kept| kept.id).collect()
}

#[test]
fn an_alert_is_marked_read_only_for_its_recipient_at_its_sequence() -> Result<()> {
    let mut db = migrated_with(crate::migrations::TESTED)?;
    let tx = write_with(&mut db, crate::migrations::TESTED)?;
    alerts(&tx);
    let a = SpaceId::from("a");
    mark_read(&tx, Some(&a), MarkedAlert { id: 1, seq: 1 });
    mark_read(&tx, Some(&a), MarkedAlert { id: 2, seq: 9 });
    mark_read(&tx, Some(&a), MarkedAlert { id: 3, seq: 3 });
    assert_eq!(marked(&tx, |kept| kept.read), [1]);
    Ok(())
}

#[test]
fn waking_and_in_chat_marks_set_only_the_alerts_named() -> Result<()> {
    let mut db = migrated_with(crate::migrations::TESTED)?;
    let tx = write_with(&mut db, crate::migrations::TESTED)?;
    alerts(&tx);
    mark_waking(&tx, 2, &"a".into());
    mark_in_chat(&tx, &[1, 3]);
    assert_eq!(marked(&tx, |kept| kept.wakes), [2]);
    assert_eq!(marked(&tx, |kept| kept.in_chat()), [1, 3, 4, 6]);
    Ok(())
}

#[test]
fn reading_in_chat_marks_read_only_the_sender_s_final_messages() -> Result<()> {
    let mut db = migrated_with(crate::migrations::TESTED)?;
    let tx = write_with(&mut db, crate::migrations::TESTED)?;
    alerts(&tx);
    mark_read_in_chat(&tx, &"a".into());
    assert_eq!(marked(&tx, |kept| kept.read), [4]);
    Ok(())
}
