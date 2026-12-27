use super::*;

#[test]
fn setup_takes_a_worktree_as_w12_and_anything_else_as_a_space() {
    let parsed = ["w12", "s3", "12"].map(|text| WorktreeOrSpace::parse(text).unwrap());

    assert!(
        matches!(
            &parsed,
            [
                WorktreeOrSpace::Worktree(_),
                WorktreeOrSpace::Space(_),
                WorktreeOrSpace::Space(_)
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

#[test]
fn cd_takes_a_dash_for_where_it_was_before() {
    let parsed = ["-", "w12", "r", "r3", "s3"].map(|text| CdTarget::parse(text).unwrap());

    assert!(
        matches!(
            &parsed,
            [
                CdTarget::Previous,
                CdTarget::Worktree(_),
                CdTarget::Checkout(None),
                CdTarget::Checkout(Some(_)),
                CdTarget::Space(_)
            ]
        ),
        "{parsed:?}"
    );
}
