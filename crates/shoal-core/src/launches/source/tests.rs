use super::*;
use shoal_protocol::launches::{ItemChoice, SpaceChoice};

#[test]
fn without_a_branch_a_base_is_kept_and_a_path_refused_before_the_agent_picker() {
    let based = Launch {
        base: Some("main".into()),
        ..Launch::default()
    };
    ensure_branch_takes(&based).unwrap();
    let placed = Launch {
        path: Some("/placed".into()),
        ..Launch::default()
    };
    let error = ensure_branch_takes(&placed).unwrap_err();
    assert!(error.to_string().starts_with("--path "), "{error}");
    let branched = Launch {
        branch: Some("fix".into()),
        ..placed
    };
    ensure_branch_takes(&branched).unwrap();
}

#[test]
fn a_repository_alone_leaves_the_source_to_the_picker() {
    let positional = Launch {
        target: Some("my-project".parse().unwrap()),
        ..Launch::default()
    };
    let flagged = Launch {
        repository: Some("my-project".into()),
        ..Launch::default()
    };
    assert!(names_nothing(&positional));
    assert!(names_nothing(&flagged));
    let linked = Launch {
        target: Some("https://forge.example/team/app/pulls/7".parse().unwrap()),
        ..Launch::default()
    };
    assert!(!names_nothing(&linked));
    let run = Launch {
        ci: Some(ItemChoice::Pick),
        ..Launch::default()
    };
    assert!(!names_nothing(&run));
}

#[test]
fn a_start_in_an_existing_workspace_keeps_its_blockers() {
    let in_workspace = Launch {
        in_workspace: Some(SpaceChoice::Space("3".parse().unwrap())),
        blockers: vec!["7".into()],
        ..Launch::default()
    };
    ensure_branch_takes(&in_workspace).unwrap();
    assert!(!names_nothing(&in_workspace));
}
