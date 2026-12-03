use std::path::PathBuf;

use crate::stand_in::Fixture;

use super::*;

#[tokio::test]
async fn a_resumed_agent_installs_skills_where_its_rendered_environment_points() {
    let fixture = Fixture::new().await;
    let repository = fixture.repository().await;
    fixture.configure_repository(
        &repository.id,
        "[caches.claude]\nscope = \"shared\"\n[env]\nCLAUDE_CONFIG_DIR = \"{cache.claude}\"\n",
    );
    let workspace = fixture.workspace_in(&repository, "one").await;
    let agent = Agent::unchecked("claude".to_owned());
    (fixture.agents)
        .install_space_skills(&*fixture.daemon, &agent, &workspace.id, None)
        .await;
    let installed = fixture.recorded.installed_skills.lock().unwrap();
    let [(installed_for, environment)] = &installed[..] else {
        panic!("one install expected: {installed:?}");
    };
    assert_eq!(installed_for, &agent);
    let directory = PathBuf::from(&environment["CLAUDE_CONFIG_DIR"]);
    assert!(directory.is_dir(), "{}", directory.display());
}

#[tokio::test]
async fn a_resumed_agent_installs_skills_where_it_launched_whatever_changed_since() {
    let fixture = Fixture::new().await;
    let repository = fixture.repository().await;
    let workspace = fixture.workspace_in(&repository, "one").await;
    let launched = BTreeMap::from([("CLAUDE_CONFIG_DIR".to_owned(), "/launched".into())]);
    // The space's config changed while the agent was paused.
    fixture.configure_repository(&repository.id, "[env]\nCLAUDE_CONFIG_DIR = \"/changed\"\n");
    let agent = Agent::unchecked("claude".to_owned());
    (fixture.agents)
        .install_space_skills(&*fixture.daemon, &agent, &workspace.id, Some(&launched))
        .await;
    let installed = fixture.recorded.installed_skills.lock().unwrap();
    let [(_, environment)] = &installed[..] else {
        panic!("one install expected: {installed:?}");
    };
    assert_eq!(environment, &launched);
}
