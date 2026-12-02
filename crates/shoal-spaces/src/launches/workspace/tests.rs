use crate::scope::Caller;
use crate::stand_in::Fixture;
use shoal_core::test_support::{global_config, repository};
use shoal_protocol::launches::{ItemChoice, Launch, LaunchSource, SpaceChoice, StartTarget};

/// A registered repository whose remote is a forge's, which Shoal never
/// reaches, and an agent that starts without limits.
pub(super) async fn offline_machine(
    manager: &Fixture,
    temp: &tempfile::TempDir,
) -> crate::model::Repository {
    manager.config.publish(global_config(
        "[machine]\nmax_heavy_agents = 1000\n[machine.overload.disk]\nenabled = false\n\
         [agents.claude]\ncommand = ['sh']\n",
    ));
    let path = repository(temp.path(), "repo");
    crate::stand_in::git(&path, &["config", "protocol.allow", "never"]);
    let remote = ["remote", "add", "origin", "https://github.com/team/repo"];
    crate::stand_in::git(&path, &remote);
    let path = path.to_str().unwrap().into();
    manager.register_repository(path, None, None).await.unwrap()
}

/// The launch of a workspace named `fix` in `repo` on issue 316, which
/// nothing reads, on `branch` when given.
fn launch_on_issue(repo: &crate::model::Repository, branch: Option<&str>) -> Launch {
    Launch {
        target: Some(StartTarget::Repository(repo.id.to_string())),
        name: Some("fix".into()),
        branch: branch.map(Into::into),
        agent: Some("claude".into()),
        issue: Some(ItemChoice::Named("316".parse().unwrap())),
        ..Launch::default()
    }
}

/// A launch on a PR `--pr` names refuses what a PR link refuses beside it,
/// a copy included, before it reads the PR.
#[tokio::test]
async fn a_pr_launch_refuses_another_branch_issue_or_repository() {
    let manager = Fixture::new().await;
    let temp = &manager.root;
    let repo = offline_machine(&manager, temp).await;
    let on_pr = |change: fn(&mut Launch)| {
        let mut launch = Launch {
            pr: Some(ItemChoice::Named("7".parse().unwrap())),
            issue: None,
            ..launch_on_issue(&repo, None)
        };
        change(&mut launch);
        launch
    };
    for (launch, refusal) in [
        (
            on_pr(|l| l.issue = Some(ItemChoice::Named("3".parse().unwrap()))),
            "--pr cannot",
        ),
        (on_pr(|l| l.branch = Some("fix".into())), "--pr cannot"),
        (
            on_pr(|l| l.repository = Some("repo".into())),
            "positional repository",
        ),
        (
            on_pr(|l| l.copy = Some(SpaceChoice::Space("4".parse().unwrap()))),
            "a copy starts",
        ),
        (
            on_pr(|l| {
                l.copy = Some(SpaceChoice::Space("4".parse().unwrap()));
                l.checkpoint = Some(1.into());
            }),
            "a copy starts",
        ),
    ] {
        let refused = manager
            .spaces
            .launch(
                &manager.daemon(),
                launch,
                LaunchSource::Manual,
                Caller::root(),
            )
            .await;
        let error = format!("{:#}", refused.unwrap_err());
        assert!(error.contains(refusal), "{error}");
    }
    assert!(manager.spaces.list_workspaces().await.unwrap().is_empty());
}
