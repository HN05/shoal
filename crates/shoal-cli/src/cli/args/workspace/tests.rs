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
