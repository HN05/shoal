use super::*;

/// A fork starts from the space it names, else the one it copies, else the
/// one it is made in where it starts in an existing workspace, else the one
/// it goes below; only a new space that copies nothing goes below the
/// space it forks.
#[test]
fn a_fork_starts_from_the_space_the_start_relates_to() {
    let space = |name: &str| -> SpaceSelector { name.parse().unwrap() };
    let named = |name: &str, keeps_parent| ForkSource::Named {
        space: space(name),
        keeps_parent,
    };
    let current = SpaceChoice::Current;
    let below = Launch {
        parent: Some(space("7")),
        ..Launch::default()
    };
    assert_eq!(fork_source(&below, current.clone()), named("7", false));
    let copy = Launch {
        copy: Some(SpaceChoice::Space(space("5"))),
        ..below.clone()
    };
    assert_eq!(fork_source(&copy, current.clone()), named("5", true));
    let into = Launch {
        in_workspace: Some(SpaceChoice::Space(space("3"))),
        ..below.clone()
    };
    let made_in = fork_source(&into, current.clone());
    assert_eq!(made_in, ForkSource::MadeIn { keeps_parent: true });
    let alone = fork_source(&Launch::default(), current);
    assert_eq!(
        alone,
        ForkSource::MadeIn {
            keeps_parent: false
        }
    );
    let picked = fork_source(&Launch::default(), SpaceChoice::Space(space("9")));
    assert_eq!(picked, named("9", false));
}
