use super::*;

#[test]
fn removal_matches_the_whole_string_and_repeated_additions_collapse() {
    let mut labels = Labels::from(["gpu".into(), "gpu=amd".into()]);
    let change = Change {
        add: Labels::from(["gpu=nvidia".into()]),
        remove: Labels::from(["gpu".into()]),
    };
    change.apply(&mut labels);
    change.apply(&mut labels);
    assert_eq!(
        labels,
        Labels::from(["gpu=nvidia".into(), "gpu=amd".into()])
    );
}

#[test]
fn owners_protect_their_states_on_addition_and_removal() {
    for (owner, label) in [
        (Owner::Space, "idle"),
        (Owner::Worktree, "dirty"),
        (Owner::Repository, "shared"),
        (Owner::Machine, "arm64"),
        (Owner::Machine, "offline"),
    ] {
        let mut change = Change {
            add: Labels::from([label.into()]),
            ..Default::default()
        };
        change.check(Owner::Profile).unwrap();
        change.check(owner).unwrap_err();
        std::mem::swap(&mut change.add, &mut change.remove);
        change.check(owner).unwrap_err();
    }
}
