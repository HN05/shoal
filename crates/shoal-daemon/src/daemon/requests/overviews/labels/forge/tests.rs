use super::*;
use crate::daemon::test_support::{manager, repository};

#[tokio::test]
async fn repository_filters_limit_the_pull_requests_to_read() -> Result<()> {
    let (root, manager) = manager().await;
    let checkout = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await?;
    let local = manager.repositories.local_config_path(&repo.id).await?;
    std::fs::create_dir_all(local.parent().unwrap())?;
    std::fs::write(local, "labels = ['ios']")?;
    let inventory = Inventory {
        manager: &manager,
        caller: Caller::root(),
        context: None,
    };
    let mut report = Report::default();
    let selected = inventory.related("r:ios", "pr", &mut report).await?;
    assert_eq!(item_names(Some(&selected), &repo, "pr"), ["pr"]);
    let empty = inventory.groups("r:other/pr").await?;
    assert!(empty.entities.is_empty(), "{empty:?}");
    let linked = SelectionSet::from([Selector::Pr(shoal_selectors::RepositoryItem {
        repository: Some(repo.number),
        number: 8,
    })]);
    assert_eq!(item_names(Some(&linked), &repo, "pr"), ["pr8"]);
    Ok(())
}

#[tokio::test]
async fn worktrees_cannot_own_pulls_and_repositories_cannot_own_threads() {
    let (_root, manager) = manager().await;
    let refusal = async |path: &str| {
        query(&manager, Caller::root(), None, Query::Target(path.into()))
            .await
            .unwrap_err()
    };
    let error = refusal("w3/pr").await;
    assert!(
        matches!(
            error.downcast_ref::<shoal_selectors::Refusal>(),
            Some(shoal_selectors::Refusal::Prefix { letters, .. }) if letters == "w"
        ),
        "{error:#}"
    );
    let error = refusal("r1/t").await.to_string();
    assert!(error.contains("name a space before a thread"), "{error}");
}
