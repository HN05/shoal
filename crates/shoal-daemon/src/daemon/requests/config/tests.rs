use crate::daemon::{
    answer::Answer,
    scope::Caller,
    test_support::{install_test_script, manager, repository},
};
use crate::protocol::{Body, ConfigMethod, ConfigTarget};

#[tokio::test]
async fn a_repository_without_a_space_names_the_agents_its_search_path_holds() {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let registered = (manager.repositories)
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let bin = temp.path().join("bin");
    std::fs::create_dir(&bin).unwrap();
    install_test_script(bin.join("claude"), "#!/bin/sh\n");
    let method = ConfigMethod::InstalledAgents {
        target: ConfigTarget::Repository(registered.id.into()),
        search_path: bin.display().to_string(),
    };

    let answer = super::handle(&manager, method, Caller::root()).await;

    let Answer::Body(Body::InstalledAgents(agents)) = answer.unwrap() else {
        panic!("the installed agents are not listed");
    };
    let names: Vec<_> = agents.iter().map(|agent| agent.name()).collect();
    assert_eq!(names, ["claude"]);
}

#[tokio::test]
async fn launch_layers_keep_references_for_the_workers_newer_global_snapshot() -> anyhow::Result<()>
{
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let registered = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await?;
    std::fs::write(checkout.join(".shoal.toml"), "agents.git_profile = 'new'\n")?;
    crate::test_support::write_global_config(
        &manager.paths,
        "[machine.git_profiles.new]\nuser.email = 'new@example.invalid'\n",
    );
    let method = ConfigMethod::LayeredConfig {
        target: ConfigTarget::Repository(registered.id.into()),
    };
    let answer = super::handle(&manager, method, Caller::root()).await?;
    let Answer::Body(Body::LayeredConfig(reply)) = answer else {
        anyhow::bail!("unexpected config answer");
    };
    let layers: shoal_core::config::repo::ConfigLayers = reply.read()?;
    let (_, settings) = shoal_core::config::configuration(&manager.paths, &layers)?;
    assert_eq!(settings.agents.git_profile.as_deref(), Some("new"));
    assert!(
        manager
            .config()
            .resolve(&layers)?
            .agents
            .git_profile
            .is_none()
    );
    Ok(())
}
