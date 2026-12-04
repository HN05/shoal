use super::super::super::fixtures::open;
use super::*;

/// A bare flag takes the space the start was made in, else the caller
/// picks one, else it is refused, naming the flag.
#[test]
fn a_bare_space_flag_takes_the_space_made_in_or_asks() {
    let made_in: SpaceId = "w1".into();
    let settled = made_in_space(Some(made_in.clone()), SpacePurpose::Copy, false).unwrap();
    assert!(matches!(settled, Step::Settled(SpaceSelector::Id(id)) if id == made_in));
    let open = open(made_in_space(None, SpacePurpose::In, true).unwrap());
    assert!(
        matches!(
            open,
            OpenChoice::Space {
                purpose: SpacePurpose::In
            }
        ),
        "{open:?}"
    );
    for (purpose, flag) in [
        (SpacePurpose::In, "--in"),
        (SpacePurpose::Copy, "--copy"),
        (SpacePurpose::Fork, "--parent"),
    ] {
        let refused = made_in_space(None, purpose, false).unwrap_err();
        assert!(refused.to_string().contains(flag), "{refused}");
    }
}

/// A `--checkpoint` alone copies the workspace the start was made in, as a
/// bare `--copy` does; a named copy keeps its name.
#[test]
fn a_checkpoint_alone_copies_the_workspace_made_in() {
    let checkpoint = Launch {
        checkpoint: Some(1.into()),
        ..Launch::default()
    };
    assert_eq!(copy_source(&checkpoint), Some(SpaceChoice::Current));
    let named = SpaceChoice::Space("3".parse().unwrap());
    let copy = Launch {
        copy: Some(named.clone()),
        ..checkpoint
    };
    assert_eq!(copy_source(&copy), Some(named));
    assert_eq!(copy_source(&Launch::default()), None);
}

/// The space a start was made in is the visible workspace its directory
/// is in, else the caller's own; a worktree the caller's scope does not
/// reach gives none, and only a fork takes a chat.
#[test]
fn the_space_made_in_is_one_the_caller_sees() {
    let own: SpaceId = "own".into();
    let other: SpaceId = "other".into();
    let spaces = [
        (own.clone(), Some(PathBuf::from("/work/own"))),
        (other.clone(), Some(PathBuf::from("/work/other"))),
    ];
    let other_root = Some(Path::new("/work/other"));
    let made_in = |spaces, root, own| MadeIn { spaces, root, own }.space_for(SpacePurpose::Copy);
    assert_eq!(made_in(&spaces, other_root, &own), Some(other));
    let only_own = &spaces[..1];
    assert_eq!(made_in(only_own, other_root, &own), Some(own.clone()));
    assert_eq!(made_in(only_own, None, &own), Some(own.clone()));
    assert_eq!(made_in(only_own, None, &"root".into()), None);
    let chat: SpaceId = "chat".into();
    let in_chat = MadeIn {
        spaces: &[(chat.clone(), None)],
        root: None,
        own: &chat,
    };
    assert_eq!(in_chat.space_for(SpacePurpose::Fork), Some(chat.clone()));
    assert_eq!(in_chat.space_for(SpacePurpose::In), None);
}
