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
