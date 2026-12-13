use crate::scope::Caller;
use crate::stand_in::Fixture;
use shoal_core::test_support::{global_config, repository};
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_protocol::launches::{ItemChoice, Launch, LaunchSource, SpaceChoice, StartTarget};
use shoal_protocol::space_names::SpaceSelector;

/// A registered repository whose remote is a forge's, which Shoal never
/// reaches, and an agent that starts without limits.
pub(super) async fn offline_machine(
    manager: &Fixture,
    temp: &tempfile::TempDir,
) -> crate::model::Repository {
    manager.config.publish(global_config(
        "[machine]\nmax_heavy_agents = 1000\n[machine.overload.disk]\nenabled = false\n\
         [agents.profiles.claude]\ncommand = ['sh']\n",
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
            "--pr, cannot",
        ),
        (on_pr(|l| l.branch = Some("fix".into())), "--pr, cannot"),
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

/// Under `control_any_space = "propose"`, a copy of a live workspace outside
/// the caller's subtree, named by its number, is refused as one the command may
/// ask to reach, by its ID, not as missing.
#[tokio::test]
async fn a_copy_of_an_outside_workspace_asks_to_reach_it() {
    copy_of_an_outside_workspace(None).await;
}

/// A copy of a checkpoint of a live outside workspace asks to reach it too,
/// rather than looking for a removed one.
#[tokio::test]
async fn a_checkpoint_copy_of_an_outside_workspace_asks_to_reach_it() {
    copy_of_an_outside_workspace(Some(shoal_ids::checkpoint_numbers::CheckpointNumber::new(
        3,
    )))
    .await;
}

/// Refuse a copy of a live workspace outside a proposing chat's subtree,
/// of `checkpoint` when given, as one to ask to reach.
async fn copy_of_an_outside_workspace(
    checkpoint: Option<shoal_ids::checkpoint_numbers::CheckpointNumber>,
) {
    let (manager, outside, lead) = outside_of_proposing_chat(&["source"]).await;
    let launch = Launch {
        copy: Some(SpaceChoice::Space(SpaceSelector::Number(outside[0].1))),
        checkpoint,
        ..Launch::default()
    };
    let copied = manager.spaces.launch_copy(&*manager, &launch, &lead).await;
    assert_eq!(outside_spaces(copied.map(drop)), vec![outside[0].0.clone()]);
}

/// A copy needs to control its source, so a caller that may only ask to
/// read a workspace outside its subtree is refused it as missing, not asked
/// for a read that could not let the copy go ahead.
#[tokio::test]
async fn a_copy_asks_to_reach_its_source_only_for_control() {
    let (manager, outside, _) = outside_of_proposing_chat(&["source"]).await;
    let given = crate::config::permissions::PermissionsConfig {
        read_any_space: Some(crate::config::permissions::Acting::Propose),
        control_any_space: Some(crate::config::permissions::Acting::Deny),
        ..Default::default()
    };
    let reader = manager.given_chat("reader", None, given).await;
    let launch = Launch {
        copy: Some(SpaceChoice::Space(SpaceSelector::Number(outside[0].1))),
        ..Launch::default()
    };
    let copied = (manager.spaces)
        .launch_copy(&*manager, &launch, &Caller::of_space(reader.id))
        .await;
    let refused = copied.map(drop).expect_err("expected a refusal");
    assert!(
        refused
            .downcast_ref::<shoal_protocol::approvals::OutsideReach>()
            .is_none(),
        "{refused:#}"
    );
}

/// A start that copies one workspace outside the caller's subtree and goes
/// below another is refused naming both, so that its command asks to reach
/// them together.
#[tokio::test]
async fn a_start_refuses_an_outside_copy_and_parent_together() {
    refuses_both(|copied, other| Launch {
        copy: Some(SpaceChoice::Space(copied)),
        parent: Some(other),
        ..Launch::default()
    })
    .await;
}

/// So is a start that copies one outside workspace and forks another's
/// session.
#[tokio::test]
async fn a_start_refuses_an_outside_copy_and_fork_source_together() {
    refuses_both(|copied, other| Launch {
        copy: Some(SpaceChoice::Space(copied)),
        fork_from: Some(SpaceChoice::Space(other)),
        ..Launch::default()
    })
    .await;
}

/// So is a start in one outside workspace below another.
#[tokio::test]
async fn a_start_refuses_an_outside_workspace_and_parent_together() {
    refuses_both(|within, other| Launch {
        in_workspace: Some(SpaceChoice::Space(within)),
        parent: Some(other),
        ..Launch::default()
    })
    .await;
}

/// A reader sees the workspace it reads, which its scope does not reach: a
/// copy of it below another outside workspace is refused naming both.
#[tokio::test]
async fn a_reader_s_copy_of_the_workspace_it_reads_and_parent_are_refused_together() {
    let (manager, outside, _) = outside_of_proposing_chat(&["host", "parent"]).await;
    let host = SpaceSelector::id(&outside[0].0);
    let repo = manager.find_repository("repo").await.unwrap();
    let given = crate::config::permissions::PermissionsConfig {
        control_any_space: Some(crate::config::permissions::Acting::Propose),
        ..Default::default()
    };
    let reader = manager.given_chat("reader", Some(&repo), given).await;
    (manager.spaces.read(&*manager, &reader.id, &[host]))
        .await
        .unwrap();
    let launch = Launch {
        copy: Some(SpaceChoice::Space(SpaceSelector::Number(outside[0].1))),
        parent: Some(SpaceSelector::Number(outside[1].1)),
        ..Launch::default()
    };
    let caller = Caller::of_space(reader.id);
    let refused = manager
        .spaces
        .refuse_named_outsiders(&*manager, &launch, &caller);
    let ids: Vec<_> = outside.iter().map(|(id, _)| id.clone()).collect();
    assert_eq!(outside_spaces(refused.await), ids);
}

/// Check the start `launch` makes of two workspaces outside a proposing
/// chat's subtree, and expect one refusal that names both.
async fn refuses_both(launch: impl FnOnce(SpaceSelector, SpaceSelector) -> Launch) {
    let (manager, outside, lead) = outside_of_proposing_chat(&["first", "second"]).await;
    let number = |at: usize| SpaceSelector::Number(outside[at].1);
    let launch = launch(number(0), number(1));
    let refused = manager
        .spaces
        .refuse_named_outsiders(&*manager, &launch, &lead);
    let ids: Vec<_> = outside.iter().map(|(id, _)| id.clone()).collect();
    assert_eq!(outside_spaces(refused.await), ids);
}

/// Workspaces of `names`, by ID and number, and a chat that proposes to
/// reach any space, whose subtree holds none of them.
async fn outside_of_proposing_chat(
    names: &[&str],
) -> (Fixture, Vec<(SpaceId, SpaceNumber)>, Caller) {
    let manager = Fixture::new().await;
    // A repository without a remote, whose workspaces start from its own
    // branch.
    let path = repository(manager.root.path(), "repo");
    let path = path.to_str().unwrap().into();
    let repo = manager.register_repository(path, None, None).await.unwrap();
    let mut outside = Vec::new();
    for name in names {
        let created = manager.create_workspace(&repo.id, (*name).into(), None, None, None);
        let id = created.await.unwrap().id;
        let number = manager.spaces.space_by_id(&id).await.unwrap().number;
        outside.push((id, number));
    }
    let given = crate::config::permissions::PermissionsConfig {
        control_any_space: Some(crate::config::permissions::Acting::Propose),
        ..Default::default()
    };
    let lead = manager.given_chat("lead", Some(&repo), given).await;
    (manager, outside, Caller::of_space(lead.id))
}

/// The spaces `result` refuses as ones to ask to reach.
fn outside_spaces(result: anyhow::Result<()>) -> Vec<SpaceId> {
    let refused = result.expect_err("expected a refusal");
    match refused.downcast_ref::<shoal_protocol::approvals::OutsideReach>() {
        Some(outside) => (outside.asking.iter())
            .filter_map(|asking| asking.space().cloned())
            .collect(),
        None => panic!("expected a refusal to ask to reach: {refused:#}"),
    }
}
