use shoal_daemon_base::callers::Caller;
use shoal_forge_types::items::create::PullOptions;
use shoal_protocol::{space_names::SpaceSelector, state::WorkspaceState};

use crate::stand_in::fixture::Fixture;

#[tokio::test]
async fn reverts_keep_the_reverted_base_and_skip_workspaces_being_removed() {
    let mut fixture = Fixture::new("").await;
    let workspace = fixture.workspace("workspace", "topic").await;
    fixture.daemon.workspaces[0].state = WorkspaceState::Removing;
    let selector = SpaceSelector::id(&workspace.id);
    let revert = |options| {
        let pull = Some("7".parse().unwrap());
        (fixture.links).revert_pull(&fixture.daemon, &selector, pull, options, Caller::root())
    };
    let elsewhere = PullOptions {
        base: Some("release".into()),
        ..PullOptions::default()
    };
    let error = revert(elsewhere).await.unwrap_err();
    assert!(error.to_string().contains("base branch"), "{error:#}");
    // Refused before the forge is consulted: the repository has no origin.
    let error = revert(PullOptions::default()).await.unwrap_err();
    assert!(
        format!("{error:#}").contains("cannot accept a PR"),
        "{error:#}"
    );
}

#[tokio::test]
async fn a_chat_reverts_from_its_repositorys_checkout() {
    let mut fixture = Fixture::new("").await;
    let chat = fixture.chat("chat", Some("repo"), "chat").await;
    let (links, daemon) = (&fixture.links, std::sync::Arc::new(fixture.daemon));
    let selector = SpaceSelector::id(&chat.id);
    // The chat reaches its checkout's forge, which this repository lacks,
    // rather than being refused as no workspace.
    let pull = || Some("7".parse().unwrap());
    let options = PullOptions::default;
    let reverted = links.revert_pull(&*daemon, &selector, pull(), options(), Caller::root());
    let started = links.start_revert(
        daemon.clone(),
        &selector,
        (pull(), options()),
        None,
        Caller::root(),
    );
    for error in [reverted.await.unwrap_err(), started.await.unwrap_err()] {
        assert!(
            format!("{error:#}").contains("need an origin remote"),
            "{error:#}"
        );
    }
}
