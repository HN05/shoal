use shoal_core::config::Config;
use shoal_protocol::model::Repository;
use shoal_schedule::placement::snapshot::{Launches, Weight};

use super::super::summaries::Origins;
use crate::stand_in::{self, Registered, StandIn};

/// The repository `id` cloned from `url`, with the local config `local`.
fn registered(id: &str, url: &str, local: Option<&str>) -> Registered {
    Registered {
        repository: Repository {
            id: id.into(),
            number: 1.into(),
            path: format!("/repositories/{id}/.checkout").into(),
            source: url.into(),
            last_used: 0,
            name: Some(id.into()),
            workspaces_dir: format!("/repositories/{id}").into(),
            contribution: false,
            shared_url: None,
        },
        local_config: local.map(Into::into),
    }
}

#[tokio::test]
async fn a_machine_launches_an_agent_its_repositorys_config_defines_only_there() {
    let root = tempfile::tempdir().unwrap();
    let hub = stand_in::hub(&root, Config::default()).await;
    let reviewer = "[agents.reviewer]\ncommand = ['sh']\n";
    let daemon = StandIn::registering(vec![
        registered("app", "https://example.com/owner/app.git", Some(reviewer)),
        registered("site", "https://example.com/owner/site.git", None),
    ]);
    let launchable = (hub.launchable(&daemon, &mut Origins::default()))
        .await
        .unwrap();
    let launches = |url: &str| {
        let origin = shoal_protocol::repository::url_key(url);
        let registered = launchable.repositories.iter().find(|r| r.origin == origin);
        registered
            .unwrap()
            .launches
            .agents
            .contains(&"reviewer".to_owned())
    };
    assert!(launches("https://example.com/owner/app.git"));
    assert!(!launches("https://example.com/owner/site.git"));
    let outside = &launchable.launches.agents;
    assert!(!outside.contains(&"reviewer".to_owned()), "{outside:?}");
}

#[tokio::test]
async fn a_machine_reports_the_modes_and_default_agent_of_each_repository() {
    let root = tempfile::tempdir().unwrap();
    let hub = stand_in::hub(&root, Config::default()).await;
    let review = "[agent]\ndefault = 'claude'\n\
                  [modes.review]\nworktree = false\nlabel = 'review'\nweight = 'light'\n";
    let daemon = StandIn::registering(vec![registered(
        "app",
        "https://example.com/owner/app.git",
        Some(review),
    )]);
    let launchable = (hub.launchable(&daemon, &mut Origins::default()))
        .await
        .unwrap();
    let app = &launchable.repositories[0].launches;
    let mode = |launches: &Launches, name: &str| {
        let found = launches.modes.iter().find(|mode| mode.name == name);
        found.map(|mode| (mode.worktree, mode.label.clone(), mode.weight))
    };
    let labelled = (false, Some("review".to_owned()), Weight::Light);
    assert_eq!(mode(app, "review"), Some(labelled));
    assert_eq!(mode(&launchable.launches, "review"), None);
    assert_eq!(app.default_agent.as_deref(), Some("claude"));
}

#[tokio::test]
async fn a_machine_reports_a_mode_only_a_global_mode_file_defines() {
    let root = tempfile::tempdir().unwrap();
    let hub = stand_in::hub(&root, Config::default()).await;
    let review = "Review the change.\n";
    shoal_core::test_support::write_beside_global_config(&hub.paths, "modes/review.md", review);
    let daemon = StandIn::registering(Vec::new());
    let launchable = (hub.launchable(&daemon, &mut Origins::default()))
        .await
        .unwrap();
    let modes = &launchable.launches.modes;
    let names: Vec<&str> = modes.iter().map(|mode| mode.name.as_str()).collect();
    assert!(names.contains(&"review"), "{names:?}");
}
