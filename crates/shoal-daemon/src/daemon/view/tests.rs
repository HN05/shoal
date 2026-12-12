use shoal_protocol::progress::ProgressChange;
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::subscriptions::records::{Record, RecordKind};

use super::*;
use crate::daemon::test_support;

fn keys(changes: &[Arc<Changes>]) -> Vec<(RecordKind, String)> {
    (changes.iter())
        .flat_map(|changes| &changes.changes)
        .map(|change| {
            let key = change.key();
            (key.kind, key.id)
        })
        .collect()
}

fn received(changes: &mut broadcast::Receiver<Arc<Changes>>) -> Vec<Arc<Changes>> {
    std::iter::from_fn(|| changes.try_recv().ok()).collect()
}

#[tokio::test]
async fn a_change_of_one_space_puts_only_that_spaces_record() {
    let (_temp, manager) = test_support::manager().await;
    let changed = test_support::chat(&manager, "changed", "chat", None, None).await;
    let other = test_support::chat(&manager, "other", "chat", None, None).await;
    manager.view.current().await.unwrap();
    let mut changes = manager.view.changes();
    let status = ProgressChange::Status(Some("Reading the logs".into()));
    let selector = SpaceSelector::id(&changed.id);
    (manager.spaces.set_progress(&*manager, &selector, status))
        .await
        .unwrap();
    manager.view.current().await.unwrap();
    let keys = keys(&received(&mut changes));
    assert_eq!(
        keys,
        [(RecordKind::Space, changed.id.to_string())],
        "{keys:?}"
    );
    assert!(!keys.iter().any(|(_, id)| id.as_str() == other.id.as_str()));
}

#[tokio::test]
async fn the_view_holds_a_write_committed_before_it_is_read() {
    let (_temp, manager) = test_support::manager().await;
    manager.view.current().await.unwrap();
    let chat = test_support::chat(&manager, "new", "chat", None, None).await;
    let thread = test_support::ask(&manager, &chat.id, "Which database?").await;
    let current = manager.view.current().await.unwrap();
    let held = |wanted: &dyn Fn(&Record) -> bool| {
        (current.records.members()).any(|member| wanted(&member.record))
    };
    assert!(held(
        &|record| matches!(record, Record::Space(space) if space.space.id == chat.id)
    ));
    assert!(held(
        &|record| matches!(record, Record::Thread(held) if held.id == thread.id)
    ));
}

#[tokio::test]
async fn a_renamed_space_derives_the_threads_that_name_it_again() {
    let (_temp, manager) = test_support::manager().await;
    let chat = test_support::chat(&manager, "before", "chat", None, None).await;
    let thread = test_support::ask(&manager, &chat.id, "Which database?").await;
    manager.view.current().await.unwrap();
    let mut changes = manager.view.changes();
    let name = shoal_protocol::space_names::SpaceName::from("after".to_owned());
    (manager
        .spaces
        .rename_space(&SpaceSelector::id(&chat.id), &name))
    .await
    .unwrap();
    manager.view.current().await.unwrap();
    let keys = keys(&received(&mut changes));
    let thread_key = (RecordKind::Thread, thread.number.thread().to_string());
    assert!(keys.contains(&thread_key), "{keys:?}");
}
