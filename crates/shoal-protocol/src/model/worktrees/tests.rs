use super::*;

fn worktree(branch: Option<&str>) -> WorktreeRef {
    WorktreeRef {
        id: WorktreeId::from("w".to_owned()),
        number: WorktreeNumber::new(3),
        path: PathBuf::from("/work/fix"),
        branch: branch.map(BranchName::from),
    }
}

fn writer(number: u32, name: &str) -> Writer {
    Writer {
        id: SpaceId::from(name.to_owned()),
        number: SpaceNumber::new(number),
        name: SpaceName::from(name.to_owned()),
    }
}

#[test]
fn a_written_worktree_names_its_branch_and_writers() {
    let written = WrittenWorktree {
        worktree: worktree(Some("fix-login")),
        writers: vec![writer(12, "fix-login"), writer(14, "pair")],
    };
    assert_eq!(
        written.described(),
        "3 on fix-login, written by s12 fix-login, s14 pair"
    );
}

#[test]
fn a_written_worktree_without_a_branch_or_writers_goes_by_its_number() {
    let written = WrittenWorktree {
        worktree: worktree(None),
        writers: Vec::new(),
    };
    assert_eq!(written.described(), "3");
}

#[test]
fn a_worktree_selector_takes_a_number_with_or_without_its_prefix() {
    let parsed: Vec<WorktreeSelector> = ["w12", "12"].map(|text| text.parse().unwrap()).into();
    let twelve = WorktreeSelector::Number(WorktreeNumber::from(12));
    assert_eq!(parsed, [twelve.clone(), twelve]);
    assert!("".parse::<WorktreeSelector>().is_err());
}
