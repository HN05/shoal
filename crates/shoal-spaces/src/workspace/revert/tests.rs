use super::*;

#[test]
fn a_committed_revert_succeeds() {
    outcome(Reverted::Committed).unwrap();
}

#[test]
fn a_conflicting_revert_names_the_files_the_base_changed() {
    let paths = vec!["src/a.rs".into(), "README.md".into()];
    let error = outcome(Reverted::Conflicts(paths)).unwrap_err();
    assert!(
        error.to_string().ends_with("src/a.rs, README.md"),
        "{error}"
    );
}

fn profiles() -> Profiles {
    let text = "[machine.git_profiles.bot]\nuser.name = 'Bot'\nuser.email = 'bot@example.com'\n";
    crate::config::Config::from_toml(text)
        .unwrap()
        .machine
        .git_profiles
}

#[test]
fn the_agent_profile_gives_the_revert_its_identity() {
    let settings = profile_settings(&profiles(), Some("bot")).unwrap();
    assert_eq!(
        settings,
        [
            ("user.email".to_owned(), "bot@example.com".to_owned()),
            ("user.name".to_owned(), "Bot".to_owned()),
        ]
    );
    assert_eq!(profile_settings(&profiles(), None).unwrap(), []);
}

#[test]
fn an_undefined_agent_profile_refuses_the_revert() {
    let error = profile_settings(&profiles(), Some("missing")).unwrap_err();
    assert!(
        format!("{error:#}").contains("agents.git_profile missing"),
        "{error:#}"
    );
}

#[tokio::test]
async fn a_failed_revert_request_counts_the_commit_it_finds() {
    let manager = crate::stand_in::Fixture::new().await;
    let repo = manager.repository("repo").await;
    let workspace = (manager.create_workspace(&repo.id, "revert-4".into(), None, None, None))
        .await
        .unwrap();
    let start = CommitId::from(
        shoal_core::test_support::git(&workspace.path, &["rev-parse", "HEAD"]).trim(),
    );
    std::fs::write(workspace.path.join("reverted"), "reverted\n").unwrap();
    shoal_core::test_support::commit_as(&workspace.path, "reverted", "Revert");
    let _held = (manager.spaces)
        .reserve_lifecycle(&workspace.id, WorkspaceState::Removing)
        .await
        .unwrap();
    let merged = MergeFacts {
        merge_commit: "1111111111111111111111111111111111111111".into(),
        head: "2222222222222222222222222222222222222222".into(),
        commits: Vec::new(),
        head_ref: None,
    };
    let selector = SpaceSelector::id(&workspace.id);
    let reverting = (&merged, "Revert", &start);
    (manager.spaces.revert_merge(&*manager, &selector, reverting))
        .await
        .unwrap();
    let elsewhere = CommitId::from("3333333333333333333333333333333333333333");
    let reverting = (&merged, "Revert", &elsewhere);
    assert!(
        manager
            .spaces
            .revert_merge(&*manager, &selector, reverting)
            .await
            .is_err()
    );
}
