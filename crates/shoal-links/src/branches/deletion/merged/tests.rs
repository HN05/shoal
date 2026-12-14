use super::*;
use proptest::prelude::*;
use shoal_forge_types::{branches::ForgeBranch, numbers::PullNumber};
use shoal_protocol::branches::{BranchSpace, SpaceWork};

fn plan_without_mappings<'a>(
    repository: &RepositoryId,
    listed: &'a [ListedBranch],
    pulls: &[OpenPull],
) -> Plan<'a> {
    super::plan(repository, listed, pulls, &HashSet::new())
}

fn merged(name: &str) -> ListedBranch {
    ListedBranch {
        branch: ForgeBranch {
            name: name.into(),
            head: format!("commit-{name}").into(),
            committed_at: None,
            protected: false,
        },
        default: false,
        merged: Some(true),
        open_prs: Vec::new(),
        space: None,
    }
}

fn owner(state: SpaceWork) -> BranchSpace {
    BranchSpace {
        id: "work".into(),
        number: 1.into(),
        name: "work".into(),
        state,
    }
}

fn pull(head: &str, base: &str, fork: bool) -> OpenPull {
    OpenPull {
        number: PullNumber::new(1),
        head: head.into(),
        base: Some(base.into()),
        fork,
    }
}

#[test]
fn open_pulls_keep_both_local_branches_and_only_the_base_for_forks() {
    let repo = RepositoryId::from("repo");
    let rows = [
        merged("head"),
        merged("base"),
        merged("fork-base"),
        merged("other"),
    ];
    let pulls = [
        pull("head", "base", false),
        pull("other", "fork-base", true),
    ];
    assert_eq!(
        plan_without_mappings(&repo, &rows, &pulls).targets,
        [BranchTarget {
            repository_id: repo,
            branch: "other".into(),
            head: "commit-other".into(),
        }]
    );
}

#[test]
fn every_workspace_keeps_its_branch_until_removal() {
    for state in [SpaceWork::Active, SpaceWork::Merged, SpaceWork::Done] {
        let mut row = merged("work");
        row.space = Some(owner(state));
        assert!(!eligible(&row, &[]), "{row:?}");
    }
}

#[test]
fn confirmation_covers_only_the_planned_repository_names_and_heads() {
    let repo = RepositoryId::from("repo");
    let rows = [merged("one"), merged("two")];
    let digest = BranchPlanDigest::of(&plan_without_mappings(&repo, &rows, &[]).targets).unwrap();
    let mut reordered = rows.clone();
    reordered.reverse();
    assert_eq!(
        plan_without_mappings(&repo, &reordered, &[])
            .confirmed(&digest)
            .unwrap(),
        [&rows[0], &rows[1]]
    );
    assert!(
        plan_without_mappings(&"other".into(), &rows, &[])
            .confirmed(&digest)
            .is_err()
    );
    assert!(
        plan_without_mappings(&repo, &rows[..1], &[])
            .confirmed(&digest)
            .is_err()
    );
    assert!(
        plan_without_mappings(&repo, &rows, &[pull("two", "main", false)])
            .confirmed(&digest)
            .is_err()
    );
    let used = HashSet::from(["two".into()]);
    assert!(
        super::plan(&repo, &rows, &[], &used)
            .confirmed(&digest)
            .is_err()
    );
    let mut current = rows.clone();
    current[1].branch.head = "new".into();
    assert!(
        plan_without_mappings(&repo, &current, &[])
            .confirmed(&digest)
            .is_err()
    );
    let mut claimed = rows;
    claimed[0].space = Some(owner(SpaceWork::Done));
    assert!(
        plan_without_mappings(&repo, &claimed, &[])
            .confirmed(&digest)
            .is_err()
    );
}

#[test]
fn unknown_and_unmerged_heads_stay_on_the_forge() {
    for status in [None, Some(false)] {
        let mut row = merged("work");
        row.merged = status;
        assert!(!eligible(&row, &[]), "{row:?}");
    }
}

proptest! {
    #![proptest_config(shoal_core::test_support::properties::config())]

    #[test]
    fn only_known_merges_without_protection_or_owners_survive(
        states in prop::collection::vec(
            (prop::option::of(any::<bool>()), any::<bool>(), any::<bool>(), any::<bool>()),
            0..32,
        )
    ) {
        let repo = RepositoryId::from("repo");
        let mut rows = Vec::new();
        let mut expected = Vec::new();
        for (i, (status, default, protected, owned)) in states.into_iter().enumerate() {
            let mut row = merged(&format!("branch-{i}"));
            row.merged = status;
            row.default = default;
            row.branch.protected = protected;
            row.space = owned.then(|| owner(SpaceWork::Active));
            if (status, default, protected, owned) == (Some(true), false, false, false) {
                expected.push(row.clone());
            }
            rows.push(row);
        }
        expected.sort_by(|a, b| a.branch.name.cmp(&b.branch.name));
        let selected = plan_without_mappings(&repo, &rows, &[]).branches;
        prop_assert_eq!(selected, expected.iter().collect::<Vec<_>>());
    }
}
