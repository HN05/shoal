use super::*;

fn started(url: &str) -> StartedRun {
    StartedRun {
        workflow: Some("deploy".into()),
        branch: "topic".into(),
        url: Some(url.into()),
        linked: false,
        warnings: Vec::new(),
    }
}

#[test]
fn a_started_run_is_linked_only_where_shoal_reads_runs() -> Result<()> {
    let forgejo = ForgeRepo::parse("https://codeberg.org/team/repo")?;
    let link = started_link(
        &forgejo,
        &started("https://codeberg.org/team/repo/actions/runs/2765"),
    );
    assert_eq!(
        link.map(|item| item.url).as_ref().map(|url| url.url()),
        Some("https://codeberg.org/team/repo/actions/runs/2765")
    );
    // Bitbucket reports a pipeline's URL but Shoal reads no pipelines, so
    // the started pipeline goes unlinked rather than failing the start.
    let bitbucket = ForgeRepo::parse("https://bitbucket.org/team/repo")?;
    let pipeline = started("https://bitbucket.org/team/repo/pipelines/results/7");
    assert_eq!(started_link(&bitbucket, &pipeline), None);
    Ok(())
}

#[tokio::test]
async fn a_list_of_every_branchs_runs_names_no_branch() {
    use shoal_core::test_support::{git, global_config, repository};
    use shoal_forge::test_support::Server;
    use shoal_protocol::{protocol::ItemContext, space_names::SpaceSelector};

    use crate::stand_in::{StandIn, service};

    let root = tempfile::tempdir().unwrap();
    let store = shoal_store::test_support::unsynced_store_with(
        root.path().join("state.db"),
        crate::migrations::TESTED,
    )
    .await
    .unwrap();
    let server = Server::start(|_| {
        let runs = serde_json::json!({"workflow_runs": []});
        (200, Vec::new(), runs.to_string().into())
    });
    let host = &server.host;
    let text = format!("[machine.forges.\"{host}\"]\ntype = \"forgejo\"\nuser_token = \"u\"\n");
    let path = repository(root.path(), "repo");
    git(
        &path,
        &[
            "remote",
            "add",
            "origin",
            &format!("http://{host}/team/repo"),
        ],
    );
    let workspace = shoal_protocol::test_support::workspace("workspace", "repo", "fix", &path);
    let links = service(root.path(), store, &text);
    let daemon = StandIn {
        workspaces: vec![workspace.clone()],
        config: Some(global_config(&text)),
        ..StandIn::default()
    };
    let target = ItemContext::space(SpaceSelector::id(&workspace.id)).into();
    let filter = RunFilter {
        branch: None,
        workflow: None,
        commit: None,
        limit: 20,
    };

    let listed = (links.list_ci_runs(
        &daemon,
        &target,
        RunsOf::EveryBranch,
        filter,
        Caller::root(),
    ))
    .await
    .unwrap();

    assert!(listed.is_empty());
    let lines: Vec<_> = server.received().into_iter().map(|r| r.line).collect();
    assert!(
        lines.iter().any(|line| line.contains("actions/runs")),
        "{lines:?}"
    );
    assert!(lines.iter().all(|line| !line.contains("ref=")), "{lines:?}");
}

#[tokio::test]
async fn only_a_chat_without_a_repository_watches_runs_beyond_its_own_repository() {
    use shoal_forge_types::items::link::Selection;
    use shoal_protocol::space_names::SpaceSelector;

    use crate::stand_in::fixture::Fixture;

    // Settled in config, the forge's type needs no probe of the network.
    let mut fixture = Fixture::new("[machine.forges.\"codeberg.org\"]\ntype = \"forgejo\"\n").await;
    fixture.origin("https://codeberg.org/team/repo");
    let workspace = fixture.workspace("workspace", "fix").await;
    let master = fixture.chat("master", None, "orchestrate").await;
    let run = Selection {
        kind: Some(LinkKind::Ci),
        input: Some(
            "https://codeberg.org/team/other/actions/runs/7"
                .parse()
                .unwrap(),
        ),
    };
    let watch = |space| (fixture.links).ensure_own_repository_run(&fixture.daemon, space, &run);
    let (workspace, master) = (
        SpaceSelector::id(&workspace.id),
        SpaceSelector::id(&master.id),
    );
    let refused = watch(&workspace).await.unwrap_err();
    assert_eq!(refused.to_string(), place::ELSEWHERE);
    // The chat's watch reads registered repositories alone, each its own.
    watch(&master).await.unwrap();
}
