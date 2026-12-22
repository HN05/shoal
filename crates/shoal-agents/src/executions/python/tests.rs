use crate::stand_in::Fixture;

#[tokio::test]
async fn an_agent_that_starts_again_gets_back_a_removed_package() {
    let fixture = Fixture::new().await;
    let package = shoal_core::python::directory(&fixture.agents.paths.state).join("shoal");
    fixture.agents.install_python().await;
    std::fs::remove_dir_all(&package).expect("remove the package");
    fixture.agents.install_python().await;
    let root = package.join("rpc/__init__.py");
    assert!(root.is_file(), "{} is missing", root.display());
}
