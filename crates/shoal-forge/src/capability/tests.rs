use super::*;

#[test]
fn a_refusal_names_the_capability() -> Result<()> {
    let forgejo = ForgeRepo::parse("https://codeberg.org/o/r.git")?;
    let error = forgejo.require(Capability::ResolveThreads).unwrap_err();
    let unsupported = error.downcast_ref::<Unsupported>();
    assert_eq!(
        unsupported.map(|refusal| refusal.capability),
        Some(Capability::ResolveThreads)
    );
    assert!(forgejo.require(Capability::CancelJobs).is_ok());
    Ok(())
}

#[tokio::test]
async fn forgejo_capabilities_follow_the_server_release() -> Result<()> {
    use crate::test_support::{Server, agent_on, repo_on};
    use shoal_forge_types::backends::ForgeKind;
    for (version, reruns, runs, exclusive) in [
        ("17.0.1+gitea-1.22.0", true, true, true),
        ("15.0.0+gitea-1.22.0", false, true, true),
        ("14.0.0+gitea-1.22.0", false, false, true),
        ("1.25.0", false, false, true),
        ("1.18.5", false, false, false),
    ] {
        let body = format!(r#"{{"version":"{version}"}}"#);
        let server = Server::start(move |_| (200, Vec::new(), body.clone().into()));
        let forgejo = repo_on(&server, ForgeKind::Forgejo, "team/repo");
        let account = agent_on(&server, "agent");
        let listed = forgejo.server_capabilities(&account).await?;
        let supported = |capability| {
            listed
                .capabilities
                .iter()
                .find(|entry| entry.capability == capability)
                .map(|entry| entry.supported)
        };
        assert_eq!(supported(Capability::RerunJobs), Some(reruns), "{version}");
        assert_eq!(supported(Capability::RunJobs), Some(runs), "{version}");
        assert_eq!(
            supported(Capability::ExclusiveLabels),
            Some(exclusive),
            "{version}"
        );
        let required = forgejo
            .require_on_server(&account, Capability::RerunJobs)
            .await;
        assert_eq!(required.is_ok(), reruns, "{version}");
        let lines: Vec<_> = server.received().into_iter().map(|r| r.line).collect();
        assert_eq!(lines, ["GET /api/v1/version"; 4]);
    }
    Ok(())
}
