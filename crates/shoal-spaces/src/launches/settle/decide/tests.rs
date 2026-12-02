use super::*;
use crate::config::modes::ModeShape;
use crate::protocol::ConfigTarget;
use crate::refusal::{Reason, Refusal};
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::launches::settling::Answers;
use shoal_protocol::launches::settling::PickedSource;
use shoal_protocol::launches::settling::SpacePurpose;
use shoal_protocol::space_names::SpaceSelector;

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

fn registered(id: &str, origin: Option<&str>) -> Registered {
    Registered {
        repository: crate::model::Repository {
            id: id.into(),
            path: format!("/work/{id}").into(),
            source: format!("/work/{id}"),
            last_used: 0,
            name: None,
            workspaces_dir: "/tmp/shoal/repo".into(),
            contribution: false,
            shared_url: None,
        },
        origin: origin.map(shoal_protocol::repository::url_key),
    }
}

fn listed(machine: &str, url: &str) -> Listed {
    Listed {
        machine: machine.to_owned(),
        machine_id: machine.into(),
        origin: Some(shoal_protocol::repository::url_key(url)),
        url: Some(url.to_owned()),
        name: url
            .rsplit('/')
            .next()
            .unwrap_or(url)
            .trim_end_matches(".git")
            .to_owned(),
        shared: false,
    }
}

const APP: &str = "https://forge.test/team/app.git";
const LIB: &str = "https://forge.test/team/lib.git";

fn options(here: usize, elsewhere: usize) -> RepositoryOptions {
    let here = (0..here).map(|n| registered(&format!("r{n}"), None).repository);
    let elsewhere = (0..elsewhere).map(|n| OriginOption {
        url: format!("https://forge.test/team/r{n}.git"),
        name: format!("r{n}"),
        machines: vec!["desk".to_owned()],
    });
    RepositoryOptions {
        here: here.collect(),
        elsewhere: elsewhere.collect(),
    }
}

/// A start that needs a repository and has none asks for one where its
/// caller picks, and is refused naming the flag where it does not.
#[test]
fn a_missing_repository_is_picked_or_refused() {
    let missing = |picks, stays| repository(None, (true, picks, stays), options(2, 1));
    let picked = open(missing(true, false).unwrap());
    assert!(
        matches!(&picked, OpenChoice::Repository { options, elsewhere } if options.len() == 2 && elsewhere.len() == 1),
        "{picked:?}"
    );
    let refused = format!("{:#}", missing(false, false).unwrap_err());
    assert!(
        refused.contains("name the repository with --repo <repository>")
            && !refused.contains("checkout"),
        "{refused}"
    );
    // Only a start that stays here could be made in a checkout here.
    let here = format!("{:#}", missing(false, true).unwrap_err());
    assert!(here.contains("run it in a registered checkout"), "{here}");
}

#[test]
fn a_start_takes_its_only_repository_without_asking() {
    let here = repository(None, (true, true, false), options(1, 0)).unwrap();
    assert!(
        matches!(here, Step::Settled(Some(Chosen::Here(_)))),
        "{here:?}"
    );
    let elsewhere = repository(None, (true, true, false), options(0, 1)).unwrap();
    assert!(
        matches!(&elsewhere, Step::Settled(Some(Chosen::Elsewhere(url))) if url.ends_with("r0.git")),
        "{elsewhere:?}"
    );
    // A caller without a terminal names it, whatever there is.
    assert!(repository(None, (true, false, false), options(1, 0)).is_err());
}

#[test]
fn a_start_that_found_or_needs_no_repository_settles_it() {
    let found = Some(Chosen::Elsewhere(APP.to_owned()));
    let kept = repository(found.clone(), (true, false, false), options(0, 0)).unwrap();
    assert!(matches!(kept, Step::Settled(ref kept) if *kept == found));
    let unneeded = repository(None, (false, false, false), options(0, 0)).unwrap();
    assert!(matches!(unneeded, Step::Settled(None)));
}

/// The machine that settles the rest never looks for a repository of its
/// own: it takes the one the start found, or the origin it carries.
#[test]
fn the_machine_that_settles_the_rest_takes_the_repository_it_is_given() {
    let id: RepositoryId = "r1".into();
    assert_eq!(
        needed_repository(Some(id.clone()), true, false).unwrap(),
        Some(id)
    );
    assert_eq!(needed_repository(None, true, true).unwrap(), None);
    assert_eq!(needed_repository(None, false, false).unwrap(), None);
    let refused = needed_repository(None, true, false).unwrap_err();
    assert!(
        refused.to_string().contains("--repo <repository>"),
        "{refused}"
    );
}

#[test]
fn a_repository_only_another_machine_registers_is_found_by_its_origin() {
    let found = registration(Found::Elsewhere(APP.to_owned()), asks_nothing()).unwrap();
    assert!(matches!(found, Step::Settled(Some(Chosen::Elsewhere(url))) if url == APP));
}

fn asks_nothing() -> Asks {
    Asks {
        picks: false,
        prompts: false,
        registers: false,
    }
}

/// The hub's repositories: this machine's first, then each origin only
/// other machines have, with the machines that have it.
#[test]
fn a_picker_offers_the_hub_s_repositories() {
    let here = vec![registered("app", Some(APP))];
    let listed = vec![
        listed("desk", APP),
        listed("desk", LIB),
        listed("laptop", LIB),
    ];
    let offered = repository_options(here, listed, None);
    let here: Vec<_> = offered
        .here
        .iter()
        .map(|repository| repository.id.to_string())
        .collect();
    assert_eq!(here, ["app"]);
    let elsewhere: Vec<_> = (offered.elsewhere.iter())
        .map(|option| (option.url.as_str(), option.machines.join(",")))
        .collect();
    assert_eq!(elsewhere, [(LIB, "desk,laptop".to_owned())]);
}

/// `--machine` narrows the picker to that machine's repositories and those
/// shared with every machine.
#[test]
fn a_start_on_a_named_machine_offers_that_machine_s_repositories() {
    let mut shared = registered("shared", None);
    shared.repository.shared_url = Some("https://forge.test/team/shared.git".to_owned());
    let here = vec![
        registered("app", Some(APP)),
        registered("own", Some(LIB)),
        shared,
    ];
    let listed = vec![listed("desk", APP), listed("laptop", LIB)];
    let offered = repository_options(here, listed, Some(&"desk".into()));
    let here: Vec<_> = offered
        .here
        .iter()
        .map(|repository| repository.id.to_string())
        .collect();
    assert_eq!(here, ["app", "shared"]);
    assert!(offered.elsewhere.is_empty(), "{:?}", offered.elsewhere);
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

/// A start runs under the global config in a mode without a repository,
/// under its repository's as a chat in a worktree, and under the
/// workspace's it goes into; otherwise its branch decides.
#[test]
fn a_start_runs_under_the_settings_its_mode_and_workspace_decide() {
    let repository: RepositoryId = "repo".into();
    let workspace: SpaceSelector = "3".parse().unwrap();
    let decided = |without, hosted, workspace: Option<&SpaceSelector>| {
        start_target(without, hosted, workspace.cloned(), Some(&repository))
    };
    let global = decided(true, true, Some(&workspace));
    assert!(
        matches!(global, StartTarget::Settled(ConfigTarget::Global)),
        "{global:?}"
    );
    let hosted = decided(false, true, Some(&workspace));
    assert!(
        matches!(hosted, StartTarget::Settled(ConfigTarget::Repository(_))),
        "{hosted:?}"
    );
    let into = decided(false, false, Some(&workspace));
    assert!(
        matches!(into, StartTarget::Settled(ConfigTarget::Space(_))),
        "{into:?}"
    );
    let branch = decided(false, false, None);
    assert!(matches!(branch, StartTarget::OfBranch), "{branch:?}");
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

/// The checks take a parent the launch names, and leave out one settling
/// took from a scoped caller's own space.
#[test]
fn the_checks_take_only_a_named_parent() {
    let launch = Launch {
        parent: Some("3".parse().unwrap()),
        ..Launch::default()
    };
    assert_eq!(as_named(&launch, true).parent, launch.parent);
    assert_eq!(as_named(&launch, false).parent, None);
}
