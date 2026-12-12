use shoal_forge_types::{
    ForgeRepo,
    ci::runner::{JobRun, Trigger},
    items::{link::LinkKind, reference::ItemRef},
    numbers::PullNumber,
};

use super::*;

fn run(trigger: Trigger, reference: Option<&str>) -> JobRun {
    let repo = ForgeRepo::parse("https://codeberg.org/owner/repo").unwrap();
    JobRun {
        url: ItemRef::numbered(&repo, LinkKind::Ci, 7).unwrap(),
        workflow: None,
        commit: "a".repeat(40).into(),
        trigger,
        reference: reference.map(str::to_owned),
        fork: false,
    }
}

#[test]
fn a_branch_job_saves_under_its_branch_and_restores_the_default_branch_after_it() {
    let feature = run(
        Trigger::Branch("feature".into()),
        Some("refs/heads/feature"),
    );
    assert_eq!(
        scopes(&feature, Some("main")),
        Scopes {
            restore: vec!["refs/heads/feature".into(), "refs/heads/main".into()],
            save: Some("refs/heads/feature".into()),
        }
    );
}

#[test]
fn a_default_branch_job_restores_its_own_entries_once() {
    let main = run(Trigger::Branch("main".into()), Some("refs/heads/main"));
    assert_eq!(scopes(&main, Some("main")).restore, ["refs/heads/main"]);
}

#[test]
fn a_pr_job_saves_under_the_pr_ref_alone() {
    let pull = Trigger::Pull {
        number: PullNumber::new(12),
    };
    let scopes = scopes(&run(pull, Some("refs/pull/12/head")), Some("main"));
    assert_eq!(scopes.save.as_deref(), Some("refs/pull/12/head"));
    assert_eq!(scopes.restore, ["refs/pull/12/head", "refs/heads/main"]);
}

#[test]
fn a_run_without_a_ref_restores_the_default_branch_and_saves_nothing() {
    let scopes = scopes(&run(Trigger::Other, None), Some("main"));
    assert_eq!(scopes.save, None);
    assert_eq!(scopes.restore, ["refs/heads/main"]);
}
