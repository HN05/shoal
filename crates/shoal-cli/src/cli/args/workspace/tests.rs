use super::*;

#[test]
fn setup_takes_a_worktree_as_w12_and_anything_else_as_a_space() {
    let parsed = ["w12", "s3", "12"].map(|text| SetupTarget::parse(text).unwrap());

    assert!(
        matches!(
            &parsed,
            [
                SetupTarget::Worktree(_),
                SetupTarget::Space(_),
                SetupTarget::Space(_)
            ]
        ),
        "{parsed:?}"
    );
}

#[test]
fn copy_takes_a_path_for_a_slash_dot_or_tilde_and_anything_else_as_a_space() {
    let parsed = ["7", "../old", "~/old", "src/old", ".old"].map(|text| copied_from(text).unwrap());

    assert!(
        matches!(
            &parsed,
            [
                CopiedFrom::Space(_),
                CopiedFrom::Path(_),
                CopiedFrom::Path(_),
                CopiedFrom::Path(_),
                CopiedFrom::Path(_)
            ]
        ),
        "{parsed:?}"
    );
}
