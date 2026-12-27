use serde_json::json;

use super::*;

fn checkpoint(number: u64) -> Checkpoint {
    serde_json::from_value(json!({
        "worktree_id": "w1",
        "repository_id": "r1",
        "number": number,
        "cause": "manual",
        "head": "a".repeat(40),
        "commit": "b".repeat(40),
        "branch": null,
        "files_omitted": false,
        "created_at": 0,
        "expires_at": 0,
    }))
    .unwrap()
}

#[tokio::test]
async fn every_page_of_checkpoints_is_read_after_the_last_one_shown() {
    let read = |after: Option<CheckpointNumber>| async move {
        let start = after.map_or(1, |after| after.get() + 1);
        let page = (start..=5).take(2).map(checkpoint).collect::<Vec<_>>();
        Ok(Some(page))
    };
    let numbers: Vec<u64> = (every_checkpoint(read).await.unwrap().iter())
        .map(|checkpoint| checkpoint.number.get())
        .collect();
    assert_eq!(numbers, [1, 2, 3, 4, 5]);
}

#[tokio::test]
async fn a_space_without_checkpoints_lists_none() {
    let read = |_| async { Ok(None) };
    assert!(every_checkpoint(read).await.unwrap().is_empty());
}

async fn read_only_workspace() -> (
    tempfile::TempDir,
    std::sync::Arc<Manager>,
    shoal_protocol::model::Workspace,
    crate::daemon::scope::Caller,
) {
    use crate::daemon::scope::{Access, Caller};
    use crate::daemon::test_support::{manager, repository};
    let (root, manager) = manager().await;
    let path = repository(root.path(), "repo");
    let registered = manager
        .repositories
        .register(path.to_str().unwrap().into(), None, None);
    let registered = registered.await.unwrap();
    let workspace = manager.create_workspace(&registered.id, "sections".into(), None, None, None);
    let workspace = workspace.await.unwrap();
    let caller = Caller {
        space_id: workspace.id.clone(),
        execution: None,
        granted: None,
        access: Access::ReadOnly,
        vouched: None,
        device: None,
    };
    (root, manager, workspace, caller)
}

#[tokio::test]
async fn a_read_only_caller_reads_its_space_s_sections() {
    let (_root, manager, workspace, caller) = read_only_workspace().await;
    let reads = SpaceReads::new(&manager, &caller, &workspace.id);
    let progress = reads
        .section(Section::Progress, &SectionPage::default())
        .await;
    assert!(progress.is_ok(), "{progress:?}");
}

#[tokio::test]
async fn a_space_s_config_section_names_the_worktree_file_that_exists() {
    let (_root, manager, workspace, caller) = read_only_workspace().await;
    let reads = SpaceReads::new(&manager, &caller, &workspace.id);
    let worktree = async || {
        let config = reads
            .section(Section::Config, &SectionPage::default())
            .await;
        let config = config.unwrap();
        let Content::Config { worktree, .. } = &config else {
            panic!("{config:?}");
        };
        worktree.clone()
    };
    assert_eq!(worktree().await, Some(workspace.path.join(".shoal.toml")));
    let nested = workspace.path.join(".shoal/config.toml");
    std::fs::create_dir_all(nested.parent().unwrap()).unwrap();
    std::fs::write(&nested, "").unwrap();
    assert_eq!(worktree().await, Some(nested));
}

fn chat_status() -> SpaceStatus {
    let path = std::path::Path::new("/work/chat");
    let chat = shoal_protocol::test_support::chat("chat", None, "chat", path);
    serde_json::from_value(json!({
        "kind": "chat", "chat": chat, "issues": [], "unread_notifications": 0,
        "cleanup_reason": {"reason": "waiting_thread"},
    }))
    .unwrap()
}

#[test]
fn a_failed_session_read_leaves_the_other_status_sections_readable() {
    let unreadable = Err(anyhow::anyhow!("the config file is unreadable"));
    let held = held_sections(chat_status(), Vec::new(), unreadable);
    assert!(
        held.iter()
            .any(|(section, _)| *section == Section::Sessions)
    );
    for (section, content) in &held {
        let read = content.is_ok();
        assert_eq!(
            read,
            *section != Section::Sessions,
            "{section}: {content:?}"
        );
    }
}
