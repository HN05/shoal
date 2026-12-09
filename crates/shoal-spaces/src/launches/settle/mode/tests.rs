use super::super::fixtures::{modes, open};
use super::*;

/// The names of the modes a mode choice offers, in its order.
fn offered(step: Step<ModeName>) -> Vec<String> {
    let OpenChoice::Mode { options } = open(step) else {
        panic!("no mode choice");
    };
    (options.into_iter())
        .map(|option| option.name.to_string())
        .collect()
}

#[test]
fn a_named_or_labelled_mode_needs_no_pick() {
    let named = choice(
        Some(ModeName::PLAN),
        LabelledMode::Unlabelled,
        true,
        ModeName::DEFAULT,
    );
    assert_eq!(named.unwrap(), ModeChoice::Named(ModeName::PLAN));
    let called = LabelledMode::Called(ModeName::PLAN);
    let labelled = choice(None, called, true, ModeName::DEFAULT).unwrap();
    assert_eq!(labelled, ModeChoice::Named(ModeName::PLAN));
}

/// A caller that picks chooses the mode; without one an unlabelled start
/// takes the default, and several labelled modes refuse it.
#[test]
fn a_caller_without_a_terminal_takes_the_default_mode_or_is_refused() {
    let unlabelled = |picks| choice(None, LabelledMode::Unlabelled, picks, ModeName::DEFAULT);
    assert_eq!(unlabelled(true).unwrap(), ModeChoice::Pick(None));
    assert_eq!(
        unlabelled(false).unwrap(),
        ModeChoice::Named(ModeName::DEFAULT)
    );
    let several = SeveralModes {
        item: "issue 8".into(),
        modes: vec![(ModeName::PLAN, "needs-plan".into())],
    };
    let labelled = |picks| {
        let several = LabelledMode::Several(several.clone());
        choice(None, several, picks, ModeName::DEFAULT)
    };
    assert_eq!(
        labelled(true).unwrap(),
        ModeChoice::Pick(Some(several.clone()))
    );
    let error = labelled(false).unwrap_err();
    assert!(error.to_string().contains("name the mode"), "{error}");
}

/// The usual mode of the kind the arguments fit comes first, so it stays
/// the default.
#[test]
fn a_mode_pick_offers_the_fitting_modes_with_the_usual_one_first() {
    let modes = modes();
    let every = picked_mode(&modes, ModeFit::default(), None).unwrap();
    assert_eq!(
        offered(every),
        ["worker", "chat", "hotfix", "master", "plan"]
    );
    let chats = ModeFit {
        worktree: Some(false),
        repository: Some(true),
        ..ModeFit::default()
    };
    let chats = picked_mode(&modes, chats, None).unwrap();
    assert_eq!(offered(chats), ["chat", "plan"]);
}

/// A start that names or places a branch is offered no mode whose
/// workspace is at a commit, which would refuse it.
#[test]
fn a_mode_pick_for_a_branch_offers_no_mode_at_a_commit() {
    let mut modes = modes();
    let at_commit = ModeShape {
        branch: false,
        ..modes["worker"].clone()
    };
    modes.insert("inspect".to_owned(), at_commit);
    let workspaces = ModeFit {
        worktree: Some(true),
        repository: Some(true),
        ..ModeFit::default()
    };
    let any = picked_mode(&modes, workspaces, None).unwrap();
    assert_eq!(offered(any), ["worker", "hotfix", "inspect"]);
    let on_branch = ModeFit {
        branch: Some(true),
        ..workspaces
    };
    let picked = picked_mode(&modes, on_branch, None).unwrap();
    assert_eq!(offered(picked), ["worker", "hotfix"]);
}

/// A reviewer's mode is never offered, so a start whose arguments fit only
/// the default and it settles on the default.
#[test]
fn a_mode_pick_never_offers_the_review_mode() {
    let mut modes = modes();
    let review = modes["worker"].clone();
    modes.insert(ModeName::REVIEW.as_str().to_owned(), review);
    let workspaces = ModeFit {
        worktree: Some(true),
        repository: Some(true),
        ..ModeFit::default()
    };
    let picked = picked_mode(&modes, workspaces, None).unwrap();
    assert_eq!(offered(picked), ["worker", "hotfix"]);
    let labelled = SeveralModes {
        item: "issue 8".into(),
        modes: vec![
            (ModeName::DEFAULT, "label".into()),
            (ModeName::REVIEW, "label".into()),
        ],
    };
    let only = picked_mode(&modes, workspaces, Some(&labelled)).unwrap();
    assert!(matches!(only, Step::Settled(mode) if mode == ModeName::DEFAULT));
}

/// Labels that call for several modes offer those alone, and one fitting
/// mode needs no pick.
#[test]
fn a_mode_pick_among_labelled_modes_offers_those() {
    let modes = modes();
    let several = |names: &[&str]| SeveralModes {
        item: "issue 8".into(),
        modes: (names.iter())
            .map(|name| (ModeName::from(*name), "label".to_owned()))
            .collect(),
    };
    let labelled = several(&["plan", "worker"]);
    let picked = picked_mode(&modes, ModeFit::default(), Some(&labelled)).unwrap();
    assert_eq!(offered(picked), ["worker", "plan"]);
    let workspaces = ModeFit {
        worktree: Some(true),
        repository: None,
        ..ModeFit::default()
    };
    let only = picked_mode(&modes, workspaces, Some(&labelled)).unwrap();
    assert!(matches!(only, Step::Settled(mode) if mode == ModeName::DEFAULT));
    let none = picked_mode(&modes, workspaces, Some(&several(&["plan"])));
    assert!(none.is_err());
}

#[test]
fn a_named_mode_refuses_what_its_kind_of_space_cannot_take() {
    let launch = Launch {
        branch: Some("fix".into()),
        ..Launch::default()
    };
    let error = ensure_fits(&launch, &ModeName::CHAT, &modes()).unwrap_err();
    assert!(error.to_string().starts_with("--branch "), "{error}");
    ensure_fits(&launch, &ModeName::DEFAULT, &modes()).unwrap();
    let unknown = ensure_fits(&launch, &"review".into(), &modes()).unwrap_err();
    assert!(unknown.to_string().contains("no mode review"), "{unknown}");
}
