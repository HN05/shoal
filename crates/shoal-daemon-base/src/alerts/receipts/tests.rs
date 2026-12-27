use super::*;
use anyhow::Result;
use shoal_store::test_support::{migrated_with, write_with};

/// The receipt of the user, with every mark and a copy, and an unread one of
/// a space.
pub(super) fn receipts() -> Vec<Receipt> {
    let marked = Receipt {
        alert_id: 1,
        recipient_id: SpaceId::root(),
        read: true,
        wakes: true,
        for_user: true,
        in_chat: true,
        attachments: vec!["/state/files/5".into()],
    };
    let unread = Receipt {
        alert_id: 2,
        recipient_id: SpaceId::from("work"),
        read: false,
        wakes: false,
        for_user: false,
        in_chat: false,
        attachments: Vec::new(),
    };
    vec![marked, unread]
}

#[test]
fn an_alert_goes_with_its_last_recipient() -> Result<()> {
    let mut db = migrated_with(crate::migrations::TESTED)?;
    let tx = write_with(&mut db, crate::migrations::TESTED)?;
    Kept::seeded(1, "a", "one").seed(&tx);
    let [a, b] = ["a", "b"].map(SpaceId::from);
    super::super::sharing::join(&tx, 1, Some(&b), &message(), false)?;
    assert!(delete_for(&tx, Some(&a), [1]));
    assert!(!delete_for(&tx, Some(&a), [1]));
    assert!(record::get(&tx.state(), 1).is_some());
    assert!(delete_for(&tx, Some(&b), [1]));
    assert!(record::get(&tx.state(), 1).is_none());
    Ok(())
}

fn message() -> NewAlert {
    use shoal_protocol::alerts::AlertKind;
    NewAlert::shoal(AlertKind::Message, About::default(), "one".into())
}
