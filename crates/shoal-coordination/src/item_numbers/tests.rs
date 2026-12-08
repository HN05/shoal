use super::*;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::test_support;
use shoal_store::Write;
use shoal_store::test_support::seeds;
use std::path::Path;

fn spaces(tx: &Write<'_>) -> Result<()> {
    seeds::ready_workspace(tx, "repo", "first", "first")?;
    let chat = test_support::chat("chat", Some("repo"), "chat", Path::new("/repo"));
    seeds::chat(tx, &chat)?;
    Ok(())
}

fn thread(tx: &Write<'_>, number: ItemNumber) -> Result<i64> {
    crate::test_support::thread(tx, &SpaceId::from("first"), number)
}

fn request(tx: &Write<'_>, key: &str, number: ItemNumber) -> Result<()> {
    let first = SpaceId::from("first");
    crate::test_support::access_request(tx, key, &first, ("port/web", key), number)
}

#[tokio::test]
async fn threads_and_requests_share_one_sequence_per_space() -> Result<()> {
    let temp = tempfile::tempdir().unwrap();
    let store = shoal_store::test_support::unsynced_store_with(
        temp.path().join("state.db"),
        crate::migrations::TESTED,
    )
    .await?;
    store
        .write(|tx| {
            spaces(tx)?;
            let next = |id: &str| next(&tx.read(), &SpaceId::from(id));
            let first = next("first")?;
            assert_eq!(
                first,
                ItemNumber {
                    space: 1.into(),
                    item: 1
                }
            );
            let opened = thread(tx, first)?;
            let second = next("first")?;
            assert_eq!(
                second,
                ItemNumber {
                    space: 1.into(),
                    item: 2
                }
            );
            request(tx, "web", second)?;
            assert_eq!(next("first")?.item, 3);
            // Another space counts from 1 on its own.
            assert_eq!(
                next("chat")?,
                ItemNumber {
                    space: 2.into(),
                    item: 1
                }
            );
            // A deleted item frees its number for the next.
            crate::threads::delete_threads(tx, &[opened])?;
            assert_eq!(next("first")?.item, 1);
            Ok(())
        })
        .await
}

#[tokio::test]
async fn a_number_of_the_other_kind_names_the_right_command() -> Result<()> {
    let temp = tempfile::tempdir().unwrap();
    let store = shoal_store::test_support::unsynced_store_with(
        temp.path().join("state.db"),
        crate::migrations::TESTED,
    )
    .await?;
    store
        .write(|tx| {
            spaces(tx)?;
            let asked = ItemNumber {
                space: 1.into(),
                item: 1,
            };
            let requested = ItemNumber {
                space: 1.into(),
                item: 2,
            };
            thread(tx, asked)?;
            request(tx, "web", requested)?;
            let refusal = |kind, number| -> Result<String> {
                Ok(unknown(&tx.read(), kind, number)?.to_string())
            };
            let refused = refusal(ItemKind::Approval, asked)?;
            assert!(refused.contains("shoal view thread"), "{refused}");
            let refused = refusal(ItemKind::Thread, requested)?;
            assert!(refused.contains("shoal approvals"), "{refused}");
            let absent = ItemNumber {
                space: 1.into(),
                item: 3,
            };
            assert!(refusal(ItemKind::Thread, absent)?.starts_with("unknown"));
            Ok(())
        })
        .await
}
