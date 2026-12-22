use super::super::super::overviews::labels::query as read;
use super::*;
use crate::daemon::test_support::{caller_in, chat, manager, repository, workspace_below};
use crate::protocol::SpaceChange;
use shoal_protocol::{
    config::repo::ConfigLayer,
    labels::{Labels, Owner, Source},
};

fn add(label: &str) -> Change {
    Change {
        add: Labels::from([label.into()]),
        ..Default::default()
    }
}

#[tokio::test]
async fn removing_shared_repository_labels_reports_the_remaining_layer() -> Result<()> {
    let (root, manager) = manager().await;
    let checkout = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await?;
    let local = manager.repositories.local_config_path(&repo.id).await?;
    std::fs::create_dir_all(local.parent().unwrap())?;
    std::fs::write(&local, "labels = ['ios']")?;
    let target = EditTarget::Repository(repo.number);
    let update = |change| edit(&manager, Caller::root(), None, target.clone(), change);
    let added = update(add("ios")).await?;
    assert_eq!(added.entities[0].labels.0["ios"].len(), 2);
    let removed = update(Change {
        remove: Labels::from(["ios".into()]),
        ..Default::default()
    })
    .await?;
    assert_eq!(
        removed.entities[0].labels.0["ios"],
        [Source::Config(ConfigLayer::LocalConfig)]
    );
    let suggestions = read(
        &manager,
        Caller::root(),
        None,
        Query::Removable(Some(target.clone())),
    )
    .await?;
    assert!(suggestions.counts.is_empty(), "{suggestions:?}");
    let space = chat(&manager, "lead", "chat", Some(&repo), None).await;
    let caller = caller_in(&SpaceSelector::id(&space.id));
    let mut method = ConfigMethod::EditLabels {
        target,
        change: add("private"),
        space: None,
        directory: None,
    };
    let denied = method
        .scope(&manager, &caller)
        .await
        .unwrap_err()
        .to_string();
    assert!(denied.contains("shared repository"), "{denied}");
    assert_eq!(std::fs::read_to_string(local)?, "labels = ['ios']");
    Ok(())
}

#[tokio::test]
async fn readers_count_only_visible_spaces_and_controls_edit_their_own_worktrees() -> Result<()> {
    let (root, manager) = manager().await;
    let checkout = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await?;
    use crate::config::permissions::{Acting, PermissionsConfig};
    use crate::daemon::test_support::given_chat;
    let confined = PermissionsConfig {
        read_any_space: Some(Acting::Deny),
        control_any_space: Some(Acting::Deny),
        ..Default::default()
    };
    let lead = given_chat(&manager, "lead", "chat", Some(&repo), None, confined).await;
    let own = SpaceSelector::id(&lead.id);
    let caller = caller_in(&own);
    let change = SpaceChange {
        labels: add("chat-label"),
        ..Default::default()
    };
    manager
        .spaces
        .set_space(&*manager, &caller, &own, change)
        .await?;
    let child = workspace_below(&manager, &repo, "feature", &lead.id, None).await;
    let child_caller = caller_in(&SpaceSelector::id(&child.id));
    let target = EditTarget::Worktree(child.repository.worktree.number);
    let report = edit(
        &manager,
        &child_caller,
        None,
        target.clone(),
        add("tree-label"),
    )
    .await?;
    assert!(
        report.entities[0].labels.0.contains_key("tree-label"),
        "{report:?}"
    );
    std::fs::write(child.path.join("new"), "changed")?;
    let dirty = read(&manager, &caller, None, Query::Target("w:dirty".into())).await?;
    assert_eq!(dirty.entities.len(), 1, "{dirty:?}");
    let other = given_chat(&manager, "other", "chat", Some(&repo), None, confined).await;
    let other = caller_in(&SpaceSelector::id(&other.id));
    edit(&manager, &other, None, target, add("denied"))
        .await
        .unwrap_err();
    let location = Location::Space(lead.id.clone());
    let suggestions = read(&manager, &caller, Some(&location), Query::Removable(None)).await?;
    assert_eq!(
        suggestions.counts.keys().collect::<Vec<_>>(),
        ["chat-label"]
    );
    read(&manager, &other, Some(&location), Query::Removable(None))
        .await
        .unwrap_err();
    for query in [
        Query::Count,
        Query::Suggest(std::time::Duration::from_secs(30)),
    ] {
        let private = read(&manager, &other, None, query).await?;
        for label in ["tree-label", "chat-label"] {
            assert!(!private.counts.contains_key(label), "{private:?}");
        }
    }
    edit(
        &manager,
        Caller::root(),
        None,
        EditTarget::Repository(repo.number),
        add("ios"),
    )
    .await?;
    let found = read(&manager, &caller, None, Query::Target("r:ios/s".into())).await?;
    assert_eq!(found.entities.len(), 2, "{found:?}");
    for group in &found.entities {
        assert!(!group.labels.0.contains_key("ios"), "{group:?}");
        assert!(!group.labels.0.contains_key("tree-label"), "{group:?}");
    }
    let visible = read(&manager, &caller, None, Query::Count).await?;
    assert_eq!(visible.counts["chat-label"][&Owner::Space], 1);
    let change = SpaceChange {
        labels: Change {
            remove: Labels::from(["chat-label".into()]),
            ..Default::default()
        },
        ..Default::default()
    };
    manager
        .spaces
        .set_space(&*manager, &caller, &own, change)
        .await?;
    let removed = read(&manager, &caller, None, Query::Count).await?;
    assert!(!removed.counts.contains_key("chat-label"), "{removed:?}");
    Ok(())
}

#[tokio::test]
async fn space_readers_cannot_discover_resources_in_a_restricted_repository() -> Result<()> {
    let (root, manager) = manager().await;
    let register = async |name: &str| {
        let checkout = repository(root.path(), name);
        manager
            .repositories
            .register(checkout.to_str().unwrap().into(), None, None)
            .await
    };
    let first = register("first").await?;
    let second = register("second").await?;
    let other = chat(&manager, "other", "chat", Some(&second), None).await;
    let own = chat(&manager, "own", "chat", Some(&first), None).await;
    let caller = caller_in(&SpaceSelector::id(&own.id));
    let path = manager.repositories.local_config_path(&second.id).await?;
    std::fs::create_dir_all(path.parent().unwrap())?;
    std::fs::write(path, "[resources.phone]\nlabels = ['private']")?;
    let resource = || Query::Target("resource.phone".into());
    let visible = read(
        &manager,
        Caller::root(),
        Some(&Location::Space(other.id.clone())),
        resource(),
    )
    .await?;
    assert_eq!(
        visible.entities[0].labels.0["private"],
        [Source::Config(ConfigLayer::LocalConfig)]
    );
    read(
        &manager,
        &caller,
        Some(&Location::Space(other.id.clone())),
        resource(),
    )
    .await
    .unwrap_err();
    Ok(())
}

#[tokio::test]
async fn machine_labels_filter_related_chats_without_changing_the_chats() -> Result<()> {
    let (_root, manager) = manager().await;
    let space = chat(&manager, "planning", "chat", None, None).await;
    let caller = Caller::root();
    let machines = read(&manager, caller, None, Query::Target("m".into())).await?;
    assert_eq!(machines.entities.len(), 1, "{machines:?}");
    let labels = &machines.entities[0].labels.0;
    assert_eq!(labels["online"], [Source::State]);
    assert_eq!(labels[std::env::consts::OS], [Source::State]);
    let target = EditTarget::Machine(None);
    let changed = edit(&manager, caller, None, target.clone(), add("xcode")).await?;
    assert_eq!(
        changed.entities[0].labels.0["xcode"],
        [Source::Config(ConfigLayer::GlobalConfig)]
    );
    let chats = read(&manager, caller, None, Query::Target("m:xcode/s".into())).await?;
    assert_eq!(chats.entities.len(), 1, "{chats:?}");
    assert_eq!(
        chats.entities[0].selector,
        shoal_selectors::Selector::Space(space.number).to_string()
    );
    assert!(
        !chats.entities[0].labels.0.contains_key("xcode"),
        "{chats:?}"
    );
    let remove = Change {
        remove: Labels::from(["xcode".into()]),
        ..Default::default()
    };
    edit(&manager, caller, None, target, remove).await?;
    let chats = read(&manager, caller, None, Query::Target("m:xcode/s".into())).await?;
    assert!(chats.entities.is_empty(), "{chats:?}");
    Ok(())
}
