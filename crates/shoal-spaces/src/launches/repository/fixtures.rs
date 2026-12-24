use crate::model::Repository;
use crate::refusal::Reason;
use crate::scope::Caller;
use crate::stand_in::{CONFIG, Fixture, items::Offline};
use shoal_protocol::launches::{Launch, LaunchSource};

pub(in crate::launches) fn repository(path: std::path::PathBuf) -> Repository {
    Repository {
        id: "repo-id".into(),
        number: 1.into(),
        workspaces_dir: path.join("workspaces"),
        path,
        source: "https://example.com/team/repo".into(),
        last_used: 0,
        name: Some("repo".into()),
        contribution: false,
        shared_url: None,
        origin: None,
    }
}

pub(in crate::launches) fn says_removed(error: &anyhow::Error) {
    assert_eq!(Reason::of(error), Some(Reason::NotFound), "{error:#}");
    assert!(
        format!("{error:#}").contains("repository repo (repo-id) was removed"),
        "{error:#}"
    );
}

/// Starts what `launch` names in a registered repository whose checkout is gone.
pub(in crate::launches) async fn start_says_removed(launch: impl FnOnce(&Repository) -> Launch) {
    configured_start_says_removed(CONFIG, launch).await;
}

pub(in crate::launches) async fn configured_start_says_removed(
    config: &str,
    launch: impl FnOnce(&Repository) -> Launch,
) {
    let manager = Fixture::supplying(config, |daemon| {
        daemon.alone();
        daemon.items = Box::new(Offline(daemon.recorded.clone()));
    })
    .await;
    let repo = manager.repository("repo").await;
    std::fs::remove_dir_all(&repo.path).unwrap();
    let daemon = manager.daemon();
    let launch = launch(&repo);
    let started = (manager.spaces).launch(&daemon, launch, LaunchSource::Manual, Caller::root());
    let error = started.await.unwrap_err();
    assert_eq!(Reason::of(&error), Some(Reason::NotFound), "{error:#}");
    let removed = format!("({}) was removed", repo.id);
    assert!(format!("{error:#}").contains(&removed), "{error:#}");
}
