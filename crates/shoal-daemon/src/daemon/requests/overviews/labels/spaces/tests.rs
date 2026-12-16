use super::*;
use crate::daemon::test_support::{ask, chat, manager};

#[tokio::test]
async fn unqualified_thread_labels_use_only_the_context_spaces_number() -> Result<()> {
    let (_root, manager) = manager().await;
    let first = chat(&manager, "first", "chat", None, None).await;
    let second = chat(&manager, "second", "chat", None, None).await;
    let own = ask(&manager, &first.id, "Ready?").await.number;
    let other = ask(&manager, &second.id, "Done?").await.number;
    assert_eq!(own.item, other.item);
    let read = async |word: String| {
        query(
            &manager,
            Caller::root(),
            Some(&Location::Space(first.id.clone())),
            Query::Target(word),
        )
        .await
    };
    for word in [format!("t{}", own.item), "t".into()] {
        let report = read(word).await?;
        assert_eq!(report.entities.len(), 1, "{report:?}");
        assert_eq!(report.entities[0].selector, own.thread().to_string());
    }
    let report = read(other.thread().to_string()).await?;
    assert_eq!(report.entities.len(), 1, "{report:?}");
    assert_eq!(report.entities[0].selector, other.thread().to_string());
    Ok(())
}
