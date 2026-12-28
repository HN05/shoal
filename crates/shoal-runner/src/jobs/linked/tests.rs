use std::path::Path;

use shoal_forge_types::{
    ForgeRepo,
    ci::runner::{JobRun, Trigger},
    items::{link::LinkKind, reference::ItemRef},
};
use shoal_protocol::{model::LinkedItem, test_support};

use super::*;

fn forge() -> ForgeRepo {
    ForgeRepo::parse("https://forge.example/team/repo").unwrap()
}

fn main_run(number: u64) -> JobRun {
    JobRun {
        url: ItemRef::numbered(&forge(), LinkKind::Ci, number).unwrap(),
        workflow: Some("ci.yml".into()),
        commit: "a".repeat(40).into(),
        trigger: Trigger::Branch("main".into()),
        reference: Some("refs/heads/main".into()),
        fork: false,
    }
}

fn workspace(id: &str, branch: &str, runs: &[&JobRun]) -> Space {
    workspace_of("repo", id, branch, runs)
}

fn workspace_of(repository: &str, id: &str, branch: &str, runs: &[&JobRun]) -> Space {
    let workspace = test_support::workspace(id, repository, branch, Path::new("/work"));
    let mut space = test_support::space(&workspace);
    space.links.related = (runs.iter())
        .map(|run| LinkedItem {
            url: run.url.clone(),
            title: None,
        })
        .collect();
    space
}

#[test]
fn a_default_branch_job_serves_the_spaces_that_link_its_run() {
    let (merged, other) = (main_run(7), main_run(8));
    let spaces = [
        workspace("merged", "fix-login", &[&merged]),
        workspace("later", "fix-ui", &[&other]),
        workspace("unrelated", "docs", &[]),
    ];
    let repository = RepositoryId::from("repo".to_owned());

    let served = run_spaces(&spaces, &forge(), &repository, &merged);

    assert_eq!(served, [SpaceId::from("merged".to_owned())]);
}

#[test]
fn a_run_is_followed_across_repositories_by_a_link_and_by_a_branch_only_in_its_own() {
    let run = JobRun {
        trigger: Trigger::Branch("fix-login".into()),
        ..main_run(7)
    };
    let spaces = [
        workspace("owner", "fix-login", &[]),
        workspace_of("other", "namesake", "fix-login", &[]),
        workspace_of("other", "watcher", "docs", &[&run]),
    ];
    let repository = RepositoryId::from("repo".to_owned());

    let followed = following(&spaces, &forge(), &repository, (&run.url, &run.trigger));
    let by_run = (SpaceId::from("watcher".to_owned()), run.url.to_string());
    let by_branch = (SpaceId::from("owner".to_owned()), "fix-login".to_owned());
    assert_eq!(followed, [by_branch, by_run]);
    // A job serves only the spaces of its own repository.
    let served = run_spaces(&spaces, &forge(), &repository, &run);
    assert_eq!(served, [SpaceId::from("owner".to_owned())]);
}
