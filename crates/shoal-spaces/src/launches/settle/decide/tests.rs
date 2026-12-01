use super::*;
use crate::config::modes::ModeShape;
use crate::refusal::{Reason, Refusal};
use shoal_protocol::launches::settling::Answers;
use shoal_protocol::launches::settling::PickedSource;

fn creating() -> Dialogue {
    Dialogue {
        answers: Answers::Picks,
        starts: Starts::Workspace,
        source: Some(PickedSource::NewBranch),
        ..Dialogue::default()
    }
}

fn shape(kind: SpaceKind, repository: bool) -> ModeShape {
    ModeShape {
        kind,
        repository,
        label: None,
    }
}

/// The worker and a hotfix mode start workspaces, chat and plan chats, and
/// master a chat without a repository.
fn modes() -> ModeShapes {
    [
        ("chat", shape(SpaceKind::Chat, true)),
        ("hotfix", shape(SpaceKind::Workspace, true)),
        ("master", shape(SpaceKind::Chat, false)),
        ("plan", shape(SpaceKind::Chat, true)),
        ("worker", shape(SpaceKind::Workspace, true)),
    ]
    .into_iter()
    .map(|(name, shape)| (name.to_owned(), shape))
    .collect()
}

fn open<T: std::fmt::Debug>(step: Step<T>) -> OpenChoice {
    match step {
        Step::Open(open) => open,
        Step::Settled(settled) => panic!("settled {settled:?}"),
    }
}

/// The names of the modes a mode choice offers, in its order.
fn offered(step: Step<ModeName>) -> Vec<String> {
    let OpenChoice::Mode { options } = open(step) else {
        panic!("no mode choice");
    };
    (options.into_iter())
        .map(|option| option.name.to_string())
        .collect()
}

/// A creation asks again for a branch name it was given that Git refuses,
/// saying why; a start refuses it.
#[test]
fn a_refused_typed_branch_name_is_asked_again() {
    let mut launch = Launch {
        branch: Some("fix..login".into()),
        ..Launch::default()
    };
    let step = arguments(&mut launch, &creating()).unwrap();
    let OpenChoice::BranchName { refused } = open(step) else {
        panic!("no branch name asked");
    };
    let refused = refused.unwrap();
    assert!(refused.contains("not a valid Git branch name"), "{refused}");
    let start = Dialogue {
        answers: Answers::Picks,
        ..Dialogue::default()
    };
    assert!(arguments(&mut launch, &start).is_err());
}

#[test]
fn an_unregistered_repository_is_offered_only_to_a_caller_that_registers() {
    let unregistered = || Found::Unregistered {
        source: "../app".into(),
        refusal: anyhow::anyhow!("no repository ../app"),
    };
    let registers = Asks {
        picks: true,
        prompts: true,
        registers: true,
    };
    let OpenChoice::Registration { source, refusal } =
        open(registration(unregistered(), registers).unwrap())
    else {
        panic!("no registration offered");
    };
    assert_eq!(
        (source.as_str(), refusal.as_str()),
        ("../app", "no repository ../app")
    );
    let scoped = Asks {
        picks: true,
        prompts: true,
        registers: false,
    };
    let error = registration(unregistered(), scoped).unwrap_err();
    assert_eq!(error.to_string(), "no repository ../app");
}

/// A start that needs a repository and has none asks for one where its
/// caller picks, is refused naming the flag where it does not, and leaves
/// it to the machine it goes to.
#[test]
fn a_missing_repository_is_picked_refused_or_left_elsewhere() {
    let missing = |pickable| repository(None, true, pickable, Vec::new());
    let picked = open(missing(Pickable::Picks).unwrap());
    assert!(
        matches!(picked, OpenChoice::Repository { .. }),
        "{picked:?}"
    );
    let refused = missing(Pickable::Refused).unwrap_err();
    assert!(refused.to_string().contains("--repo"), "{refused}");
    assert!(matches!(
        missing(Pickable::Elsewhere).unwrap(),
        Step::Settled(None)
    ));
    let unneeded = repository(None, false, Pickable::Refused, Vec::new()).unwrap();
    assert!(matches!(unneeded, Step::Settled(None)));
}

#[test]
fn the_issue_is_picked_before_the_pr_and_the_run() {
    let launch = Launch {
        issue: Some(ItemChoice::Pick),
        ci: Some(ItemChoice::Pick),
        ..Launch::default()
    };
    assert_eq!(picked_item(&launch), Some(Picked::Item(ItemKind::Issue)));
    let run = Launch {
        ci: Some(ItemChoice::Pick),
        ..Launch::default()
    };
    assert_eq!(picked_item(&run), Some(Picked::Run));
    assert_eq!(picked_item(&Launch::default()), None);
}

/// Without a terminal, a pick is refused naming the flag that names the
/// item.
#[test]
fn an_unpicked_item_names_its_flag() {
    let issue = Picked::Item(ItemKind::Issue).unpicked().to_string();
    assert!(issue.contains("--issue"), "{issue}");
    let run = Picked::Run.unpicked().to_string();
    assert!(run.contains("--ci"), "{run}");
}

#[test]
fn a_named_or_labelled_mode_needs_no_pick() {
    let named = mode(
        Some(ModeName::PLAN),
        LabelledMode::Unlabelled,
        true,
        ModeName::DEFAULT,
    );
    assert_eq!(named.unwrap(), ModeChoice::Named(ModeName::PLAN));
    let called = LabelledMode::Called(ModeName::PLAN);
    let labelled = mode(None, called, true, ModeName::DEFAULT).unwrap();
    assert_eq!(labelled, ModeChoice::Named(ModeName::PLAN));
}

/// A caller that picks chooses the mode; without one an unlabelled start
/// takes the default, and several labelled modes refuse it.
#[test]
fn a_caller_without_a_terminal_takes_the_default_mode_or_is_refused() {
    let unlabelled = |picks| mode(None, LabelledMode::Unlabelled, picks, ModeName::DEFAULT);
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
        mode(None, several, picks, ModeName::DEFAULT)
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
        kind: Some(SpaceKind::Chat),
        repository: Some(true),
    };
    let chats = picked_mode(&modes, chats, None).unwrap();
    assert_eq!(offered(chats), ["chat", "plan"]);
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
        kind: Some(SpaceKind::Workspace),
        repository: None,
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

/// A start that names nothing asks for its source, and one whose caller
/// picked a new branch begins as a chat, which refuses a base.
#[test]
fn a_start_naming_nothing_asks_its_source_or_begins_as_a_chat() {
    let start = Dialogue::default();
    let picked = source(&Launch::default(), &start, true).unwrap();
    assert_eq!(picked, Source::Pick);
    let new_branch = Dialogue {
        source: Some(PickedSource::NewBranch),
        ..start.clone()
    };
    let begins = source(&Launch::default(), &new_branch, true).unwrap();
    assert_eq!(begins, Source::Settled);
    let based = Launch {
        base: Some("main".into()),
        ..Launch::default()
    };
    let refused = source(&based, &new_branch, true).unwrap_err();
    assert!(refused.to_string().starts_with("--base "), "{refused}");
    assert_eq!(
        source(&Launch::default(), &start, false).unwrap(),
        Source::Settled
    );
}

/// A creation needs a branch: it asks the source, then the new branch's
/// name, and without a terminal it is refused naming the flags that give
/// one.
#[test]
fn a_creation_asks_for_its_branch_or_is_refused() {
    let unnamed = Dialogue {
        source: None,
        ..creating()
    };
    let launch = Launch::default();
    assert_eq!(source(&launch, &unnamed, true).unwrap(), Source::Pick);
    assert_eq!(source(&launch, &creating(), true).unwrap(), Source::Name);
    let refused = source(&launch, &unnamed, false).unwrap_err();
    assert!(refused.to_string().contains("--branch"), "{refused}");
    let named = Launch {
        branch: Some("fix".into()),
        ..Launch::default()
    };
    assert_eq!(source(&named, &creating(), true).unwrap(), Source::Settled);
}

/// An existing branch picked as the source is picked among the branches
/// next, for a start and a creation alike.
#[test]
fn an_existing_branch_source_asks_for_the_branch() {
    for starts in [Starts::Agent, Starts::Workspace] {
        let existing = Dialogue {
            starts,
            source: Some(PickedSource::ExistingBranch),
            ..creating()
        };
        assert_eq!(
            source(&Launch::default(), &existing, true).unwrap(),
            Source::Branch
        );
    }
}

/// The caller picks among the installed agents; with none, as for a caller
/// that does not pick, the agent stays unnamed for the launch to resolve.
#[test]
fn without_a_default_the_agent_is_picked_or_left_to_the_launch() {
    let OpenChoice::Agent { options } = open(agent_choice(vec![Agent::from("claude")])) else {
        panic!("no agent choice");
    };
    assert_eq!(options, [Agent::from("claude")]);
    assert!(matches!(agent_choice(Vec::new()), Step::Settled(None)));
}

#[test]
fn only_a_stopped_agent_asks_whether_to_resume_or_replace_it() {
    let stopped: anyhow::Error = Refusal::new(Reason::StoppedAgent, "stopped").into();
    assert!(asks_about_stopped(&stopped, true));
    assert!(!asks_about_stopped(&stopped, false));
    let other: anyhow::Error = Refusal::new(Reason::NotFound, "gone").into();
    assert!(!asks_about_stopped(&other, true));
}

/// Another machine settles the repository of a start that goes there or
/// below its space, whatever the caller answers here.
#[test]
fn a_start_that_goes_elsewhere_leaves_its_repository_there() {
    let asks = |picks| Asks {
        picks,
        prompts: picks,
        registers: false,
    };
    assert_eq!(pickable(true, asks(true)), Pickable::Elsewhere);
    assert_eq!(pickable(false, asks(true)), Pickable::Picks);
    assert_eq!(pickable(false, asks(false)), Pickable::Refused);
}

#[test]
fn a_chat_mode_in_an_existing_workspace_hosts_a_chat_there() {
    let in_workspace = |mode: ModeName| Launch {
        in_workspace: Some(shoal_protocol::launches::SpaceChoice::Space(
            "3".parse().unwrap(),
        )),
        mode: Some(mode),
        ..Launch::default()
    };
    assert!(hosts_chat(&in_workspace(ModeName::PLAN), &modes()));
    assert!(!hosts_chat(&in_workspace(ModeName::DEFAULT), &modes()));
    let new = Launch {
        mode: Some(ModeName::PLAN),
        ..Launch::default()
    };
    assert!(!hosts_chat(&new, &modes()));
}

/// A mode no config defines is refused once the launch's repository is
/// known, and left to later rounds before then, while a known mode refuses
/// what its kind cannot take either way.
#[test]
fn an_unknown_mode_waits_for_the_repository_that_may_define_it() {
    let launch = Launch {
        branch: Some("fix".into()),
        ..Launch::default()
    };
    let unknown: ModeName = "custom".into();
    named_mode_fits(&launch, &unknown, &modes(), false).unwrap();
    let refused = named_mode_fits(&launch, &unknown, &modes(), true).unwrap_err();
    assert!(refused.to_string().contains("no mode custom"), "{refused}");
    let chat = named_mode_fits(&launch, &ModeName::CHAT, &modes(), false).unwrap_err();
    assert!(chat.to_string().starts_with("--branch "), "{chat}");
}
