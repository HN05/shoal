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
    let workspace = test_support::workspace(id, "repo", branch, Path::new("/work"));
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
