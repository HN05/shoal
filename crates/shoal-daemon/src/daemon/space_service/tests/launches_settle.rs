//! Settling a start with its caller: each kind of choice a terminal
//! answers, and the defaults and refusals of a start without one.
use std::collections::BTreeMap;
use std::path::Path;

use crate::daemon::space_service::tests::launches_workspace::offline_machine;
use crate::daemon::test_support::{global_config, manager, repository};
use crate::daemon::{Manager, scope::Caller};
use crate::model::Repository;
use shoal_protocol::agent::Agent;
use shoal_protocol::config::modes::ModeName;
use shoal_protocol::forge::items::link::ItemKind;
use shoal_protocol::launches::{
    ItemChoice, Launch, Setup, SpaceChoice, StartTarget,
    settling::{
        Answer, Answers, Dialogue, OpenChoice, PickedSource, Settled, Settling, SpacePurpose,
        Starts,
    },
};
use shoal_protocol::space_names::SpaceSelector;

/// The dialogue of a caller on a terminal, which starts `starts`.
fn terminal(starts: Starts) -> Dialogue {
    Dialogue {
        answers: Answers::Picks,
        starts,
        ..Dialogue::default()
    }
}

/// A start or creation as the caller sent it, with the answers so far.
struct Start<'a> {
    manager: &'a Manager,
    launch: Launch,
    dialogue: Dialogue,
}

impl Start<'_> {
    async fn round(&self) -> anyhow::Result<Settling> {
        let launch = self.launch.clone();
        (self.manager.spaces)
            .settle_launch(self.manager, launch, &self.dialogue, Caller::root())
            .await
    }

    /// The choice the next round leaves open.
    async fn opened(&self) -> OpenChoice {
        match self.round().await.unwrap() {
            Settling::Open(open) => open,
            other => panic!("left nothing open: {other:?}"),
        }
    }

    async fn settled(&self) -> Settled {
        match self.round().await.unwrap() {
            Settling::Settled(settled) => *settled,
            other => panic!("not settled: {other:?}"),
        }
    }

    async fn refusal(&self) -> String {
        format!("{:#}", self.round().await.unwrap_err())
    }

    fn answer(&mut self, answer: Answer) {
        answer.apply(&mut self.launch, &mut self.dialogue);
    }
}

/// A registered repository without a remote, under config that runs the
/// `claude` agent with `sh` and names no default agent.
async fn local_machine(manager: &Manager, temp: &tempfile::TempDir) -> Repository {
    manager.publish_config(global_config(
        "[machine]\nmax_heavy_agents = 1000\n[machine.overload.disk]\nenabled = false\n\
         [agents.claude]\ncommand = ['sh']\n",
    ));
    let path = repository(temp.path(), "repo");
    let path = path.to_str().unwrap().into();
    manager
        .repositories
        .register(path, None, None)
        .await
        .unwrap()
}

/// A launch in `repo` that names nothing else, from a caller whose search
/// path holds only `sh`, which runs the configured `claude`.
fn in_repository(repo: &Repository, temp: &Path) -> Launch {
    let bin = temp.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let sh = bin.join("sh");
    if !sh.exists() {
        std::os::unix::fs::symlink("/bin/sh", sh).unwrap();
    }
    let path = bin.to_str().unwrap().to_owned();
    Launch {
        target: Some(StartTarget::Repository(repo.id.to_string())),
        setup_env: Some(BTreeMap::from([("PATH".to_owned(), path)])),
        ..Launch::default()
    }
}

/// A terminal start that names only its repository picks its mode, then
/// what its workspace starts from, then its agent, which no default names.
#[tokio::test]
async fn a_terminal_start_picks_its_mode_source_and_agent() {
    let (temp, manager) = manager().await;
    let repo = local_machine(&manager, &temp).await;
    let mut start = Start {
        manager: &manager,
        launch: in_repository(&repo, temp.path()),
        dialogue: terminal(Starts::Agent),
    };
    let OpenChoice::Mode { options } = start.opened().await else {
        panic!("no mode asked");
    };
    assert_eq!(options[0].name, ModeName::DEFAULT, "{options:?}");
    start.answer(Answer::Mode(ModeName::DEFAULT));
    let OpenChoice::Source = start.opened().await else {
        panic!("no source asked");
    };
    start.answer(Answer::Source(PickedSource::ExistingBranch));
    let OpenChoice::Branch { options } = start.opened().await else {
        panic!("no branch asked");
    };
    assert!(
        options.iter().any(|branch| branch.branch == "main"),
        "{options:?}"
    );
    start.dialogue.source = Some(PickedSource::NewBranch);
    let OpenChoice::Agent { options } = start.opened().await else {
        panic!("no agent asked");
    };
    assert_eq!(options, [Agent::from("claude")]);
    start.answer(Answer::Agent("claude".into()));
    let settled = start.settled().await;
    assert_eq!(
        (settled.mode, settled.agent),
        (ModeName::DEFAULT, Some("claude".into()))
    );
    assert_eq!(start.launch.mode, Some(ModeName::DEFAULT));
}

/// A bare start outside a checkout on a terminal picks its mode first,
/// among this machine's, and its repository only where that mode has one.
#[tokio::test]
async fn a_bare_start_picks_its_mode_before_its_repository() {
    let (temp, manager) = manager().await;
    let repo = local_machine(&manager, &temp).await;
    let bare = |mode| Start {
        manager: &manager,
        launch: Launch {
            target: None,
            mode,
            ..in_repository(&repo, temp.path())
        },
        dialogue: terminal(Starts::Agent),
    };
    let OpenChoice::Mode { options } = bare(None).opened().await else {
        panic!("no mode asked first");
    };
    assert_eq!(options[0].name, ModeName::DEFAULT, "{options:?}");
    let OpenChoice::Agent { .. } = bare(Some(ModeName::ORCHESTRATE)).opened().await else {
        panic!("a mode without a repository asked for more than its agent");
    };
    for mode in [ModeName::DEFAULT, ModeName::CHAT] {
        let OpenChoice::Repository { options, .. } = bare(Some(mode.clone())).opened().await else {
            panic!("no repository asked for {mode}");
        };
        assert!(
            options.iter().any(|option| option.id == repo.id),
            "{options:?}"
        );
    }
    let mut unpicked = bare(None);
    unpicked.dialogue.answers = Answers::Nothing;
    let refusal = unpicked.refusal().await;
    assert!(refusal.contains("--repo"), "{refusal}");
}

/// Without a terminal, a start takes the default mode and agent. Without a
/// default agent here it leaves the agent unnamed for the launch, which the
/// machine the hub places it on resolves or refuses; the launch keeps
/// leaving both unnamed for the machine it goes to.
#[tokio::test]
async fn a_start_without_a_terminal_takes_the_defaults() {
    let (temp, manager) = manager().await;
    let repo = offline_machine(&manager, &temp).await;
    let start = Start {
        manager: &manager,
        launch: in_repository(&repo, temp.path()),
        dialogue: Dialogue::default(),
    };
    let unnamed = start.settled().await;
    assert_eq!((unnamed.mode, unnamed.agent), (ModeName::DEFAULT, None));
    manager.publish_config(global_config(
        "[machine]\nmax_heavy_agents = 1000\n[machine.overload.disk]\nenabled = false\n\
         [agents.claude]\ncommand = ['sh']\n[agent]\ndefault = 'claude'\n",
    ));
    let settled = start.settled().await;
    assert_eq!(
        (settled.mode, settled.agent),
        (ModeName::DEFAULT, Some("claude".into()))
    );
    assert_eq!((start.launch.mode, start.launch.agent), (None, None));
}

/// A start on an issue by number outside any checkout asks for the
/// repository on a terminal, and is refused naming the flag without one.
#[tokio::test]
async fn an_issue_number_without_a_repository_asks_for_one() {
    let (temp, manager) = manager().await;
    let repo = offline_machine(&manager, &temp).await;
    // With one repository, a terminal takes it without asking.
    let other = repository(temp.path(), "other");
    let other = other.to_str().unwrap().into();
    manager
        .repositories
        .register(other, None, None)
        .await
        .unwrap();
    let mut start = Start {
        manager: &manager,
        launch: Launch {
            target: Some("7".parse().unwrap()),
            mode: Some(ModeName::DEFAULT),
            ..in_repository(&repo, temp.path())
        },
        dialogue: terminal(Starts::Agent),
    };
    let OpenChoice::Repository { options, .. } = start.opened().await else {
        panic!("no repository asked");
    };
    assert!(
        options.iter().any(|option| option.id == repo.id),
        "{options:?}"
    );
    start.dialogue.answers = Answers::Nothing;
    let refusal = start.refusal().await;
    assert!(refusal.contains("--repo"), "{refusal}");
}

/// An issue the start asks for without naming it is refused without a
/// terminal, naming `--issue`, before anything reads the forge.
#[tokio::test]
async fn an_unnamed_issue_without_a_terminal_names_its_flag() {
    let (temp, manager) = manager().await;
    let repo = offline_machine(&manager, &temp).await;
    let start = Start {
        manager: &manager,
        launch: Launch {
            issue: Some(ItemChoice::Pick),
            ..in_repository(&repo, temp.path())
        },
        dialogue: Dialogue::default(),
    };
    let refusal = start.refusal().await;
    assert!(refusal.contains("--issue"), "{refusal}");
}

/// A checkout the user names that no registered repository is, the user's
/// own terminal may register; a start without one is refused.
#[tokio::test]
async fn an_unregistered_checkout_is_offered_for_registration() {
    let (temp, manager) = manager().await;
    offline_machine(&manager, &temp).await;
    let other = repository(temp.path(), "other");
    let mut start = Start {
        manager: &manager,
        launch: Launch {
            repository: Some(other.to_str().unwrap().to_owned()),
            ..Launch::default()
        },
        dialogue: terminal(Starts::Agent),
    };
    let OpenChoice::Registration { source, .. } = start.opened().await else {
        panic!("no registration offered");
    };
    assert_eq!(Path::new(&source), other);
    start.dialogue.answers = Answers::Nothing;
    let refusal = start.refusal().await;
    assert!(refusal.contains("other"), "{refusal}");
}

/// A start in a workspace whose agent stopped asks whether to resume or
/// replace it, also on a terminal without a picker; replacing it settles
/// the start. Without a terminal nothing asks, and the launch refuses it.
#[tokio::test]
async fn a_stopped_agent_is_resumed_or_replaced() {
    let (temp, manager) = manager().await;
    let repo = local_machine(&manager, &temp).await;
    let workspace =
        manager.create_workspace(&repo.id, "work".into(), Some("main".into()), None, None);
    let workspace = workspace.await.unwrap();
    (manager.agents.seed_stopping(
        &workspace.id,
        &shoal_ids::execution_ids::ExecutionId::from("stopped-agent".to_owned()),
        &shoal_protocol::executions::TrackedAgent::named("claude"),
    ))
    .await
    .unwrap();
    let mut start = Start {
        manager: &manager,
        launch: Launch {
            in_workspace: Some(SpaceChoice::Space(SpaceSelector::id(&workspace.id))),
            mode: Some(ModeName::DEFAULT),
            agent: Some("claude".into()),
            ..Launch::default()
        },
        dialogue: Dialogue {
            answers: Answers::Prompts,
            ..Dialogue::default()
        },
    };
    let OpenChoice::StoppedAgent { id, .. } = start.opened().await else {
        panic!("no stopped agent asked about");
    };
    assert_eq!(id, workspace.id);
    start.dialogue.answers = Answers::Prompts;
    start.answer(Answer::Replace);
    let settled = start.settled().await;
    assert_eq!(settled.mode, ModeName::DEFAULT);
}

/// A creation that names no branch picks its source, then the name of the
/// new branch, which Git must take; without a terminal it is refused,
/// naming `--branch`.
#[tokio::test]
async fn a_creation_picks_its_source_and_names_its_branch() {
    let (temp, manager) = manager().await;
    let repo = local_machine(&manager, &temp).await;
    let mut start = Start {
        manager: &manager,
        launch: in_repository(&repo, temp.path()),
        dialogue: terminal(Starts::Workspace),
    };
    let OpenChoice::Source = start.opened().await else {
        panic!("no source asked");
    };
    start.answer(Answer::Source(PickedSource::NewBranch));
    let OpenChoice::BranchName { refused: None } = start.opened().await else {
        panic!("no branch name asked");
    };
    start.answer(Answer::BranchName("fix..login".into()));
    let OpenChoice::BranchName {
        refused: Some(refused),
    } = start.opened().await
    else {
        panic!("the refused name was not asked again");
    };
    assert!(refused.contains("not a valid Git branch name"), "{refused}");
    start.answer(Answer::BranchName("fix-login".into()));
    let settled = start.settled().await;
    assert_eq!((settled.mode, settled.agent), (ModeName::DEFAULT, None));
    let unnamed = Start {
        manager: &manager,
        launch: in_repository(&repo, temp.path()),
        dialogue: Dialogue {
            starts: Starts::Workspace,
            ..Dialogue::default()
        },
    };
    let refusal = unnamed.refusal().await;
    assert!(refusal.contains("--branch"), "{refusal}");
}

/// An issue or PR a creation picks as its source is picked next, and
/// without a terminal it is refused, naming its flag.
#[tokio::test]
async fn a_creation_picks_the_issue_or_pr_its_source_names() {
    let (temp, manager) = manager().await;
    let repo = local_machine(&manager, &temp).await;
    for (answer, flag) in [
        (Answer::SourceItem(ItemKind::Issue), "--issue"),
        (Answer::SourceItem(ItemKind::Pr), "--pr"),
    ] {
        let mut start = Start {
            manager: &manager,
            launch: in_repository(&repo, temp.path()),
            dialogue: Dialogue {
                starts: Starts::Workspace,
                ..Dialogue::default()
            },
        };
        start.answer(answer);
        let refusal = start.refusal().await;
        assert!(refusal.contains(flag), "{refusal}");
    }
}

/// A start on the branch of an existing workspace checks its agent under
/// that workspace's settings, which may define it alone.
#[tokio::test]
async fn an_agent_only_the_branchs_workspace_defines_is_taken() {
    let (temp, manager) = manager().await;
    let repo = local_machine(&manager, &temp).await;
    let workspace =
        manager.create_workspace(&repo.id, "topic".into(), Some("main".into()), None, None);
    let workspace = workspace.await.unwrap();
    std::fs::write(
        workspace.path.join(".shoal.toml"),
        "[agents.custom]\ncommand = ['sh']\n",
    )
    .unwrap();
    let start = Start {
        manager: &manager,
        launch: Launch {
            branch: Some("topic".into()),
            mode: Some(ModeName::DEFAULT),
            agent: Some("custom".into()),
            ..in_repository(&repo, temp.path())
        },
        dialogue: Dialogue::default(),
    };
    let settled = start.settled().await;
    assert_eq!(settled.agent, Some("custom".into()));
}

/// A chat in an existing workspace's worktree runs under its repository's
/// settings, so it takes the repository's default agent, whatever the
/// workspace's says.
#[tokio::test]
async fn a_chat_in_a_workspace_takes_its_repositorys_default_agent() {
    let (temp, manager) = manager().await;
    let repo = local_machine(&manager, &temp).await;
    manager.publish_config(global_config(
        "[machine]\nmax_heavy_agents = 1000\n[machine.overload.disk]\nenabled = false\n\
         [agents.claude]\ncommand = ['sh']\n[agent]\ndefault = 'claude'\n",
    ));
    let workspace =
        manager.create_workspace(&repo.id, "work".into(), Some("main".into()), None, None);
    let workspace = workspace.await.unwrap();
    std::fs::write(
        workspace.path.join(".shoal.toml"),
        "[agent]\ndefault = 'ghost'\n[agents.ghost]\ncommand = ['no-such-program']\n",
    )
    .unwrap();
    let start = Start {
        manager: &manager,
        launch: Launch {
            in_workspace: Some(SpaceChoice::Space(SpaceSelector::id(&workspace.id))),
            mode: Some(ModeName::CHAT),
            ..Launch::default()
        },
        dialogue: Dialogue::default(),
    };
    let settled = start.settled().await;
    assert_eq!(
        (settled.mode, settled.agent),
        (ModeName::CHAT, Some("claude".into()))
    );
}

/// Below a master session, which takes children in any repository, the
/// user's terminal may register the repository a start names.
#[tokio::test]
async fn an_unregistered_repository_is_offered_below_a_master_session() {
    let (temp, manager) = manager().await;
    local_machine(&manager, &temp).await;
    let master = crate::daemon::test_support::chat(&manager, "master", "orchestrate", None, None);
    let master = master.await;
    let other = repository(temp.path(), "other");
    let start = Start {
        manager: &manager,
        launch: Launch {
            repository: Some(other.to_str().unwrap().to_owned()),
            parent: Some(SpaceSelector::id(&master.id)),
            ..Launch::default()
        },
        dialogue: terminal(Starts::Agent),
    };
    let OpenChoice::Registration { .. } = start.opened().await else {
        panic!("no registration offered");
    };
}

/// A bare `--copy` outside a workspace is picked before anything that
/// reads the settings the copied workspace gives, and once copied, a mode
/// that starts a chat refuses it.
#[tokio::test]
async fn a_copy_is_picked_before_the_mode_that_refuses_it() {
    let (temp, manager) = manager().await;
    let repo = local_machine(&manager, &temp).await;
    let workspace =
        manager.create_workspace(&repo.id, "work".into(), Some("main".into()), None, None);
    let workspace = workspace.await.unwrap();
    let mut start = Start {
        manager: &manager,
        launch: Launch {
            mode: Some(ModeName::CHAT),
            copy: Some(SpaceChoice::Current),
            directory: Some(temp.path().to_owned()),
            ..Launch::default()
        },
        dialogue: terminal(Starts::Agent),
    };
    let OpenChoice::Space { purpose } = start.opened().await else {
        panic!("no space asked");
    };
    assert_eq!(purpose, SpacePurpose::Copy);
    start.answer(Answer::Space(purpose, SpaceSelector::id(&workspace.id)));
    let refusal = start.refusal().await;
    assert!(refusal.starts_with("--copy "), "{refusal}");
}

/// A bare `--in` outside a workspace is picked on a terminal and refused,
/// naming the flag, without one.
#[tokio::test]
async fn a_bare_in_outside_a_workspace_is_picked_or_refused() {
    let (temp, manager) = manager().await;
    local_machine(&manager, &temp).await;
    let mut start = Start {
        manager: &manager,
        launch: Launch {
            in_workspace: Some(SpaceChoice::Current),
            directory: Some(temp.path().to_owned()),
            ..Launch::default()
        },
        dialogue: terminal(Starts::Agent),
    };
    let OpenChoice::Space { purpose } = start.opened().await else {
        panic!("no space asked");
    };
    assert_eq!(purpose, SpacePurpose::In);
    start.dialogue.answers = Answers::Nothing;
    let refusal = start.refusal().await;
    assert!(refusal.contains("--in"), "{refusal}");
}

/// A bare `--in` made in a workspace starts there, in a mode only that
/// workspace's own config defines.
#[tokio::test]
async fn a_bare_in_takes_the_workspace_made_in_and_its_modes() {
    let (temp, manager) = manager().await;
    let repo = local_machine(&manager, &temp).await;
    let workspace =
        manager.create_workspace(&repo.id, "work".into(), Some("main".into()), None, None);
    let workspace = workspace.await.unwrap();
    std::fs::write(
        workspace.path.join(".shoal.toml"),
        "[modes.triage]\nworktree = false\n",
    )
    .unwrap();
    let start = Start {
        manager: &manager,
        launch: Launch {
            in_workspace: Some(SpaceChoice::Current),
            mode: Some("triage".into()),
            directory: Some(workspace.path.clone()),
            ..Launch::default()
        },
        dialogue: Dialogue::default(),
    };
    let settled = start.settled().await;
    assert_eq!(settled.mode, "triage");
}

/// A mode no config of the start's repository defines is refused.
#[tokio::test]
async fn an_unknown_mode_is_refused() {
    let (temp, manager) = manager().await;
    let repo = local_machine(&manager, &temp).await;
    let start = Start {
        manager: &manager,
        launch: Launch {
            mode: Some("missing".into()),
            ..in_repository(&repo, temp.path())
        },
        dialogue: Dialogue::default(),
    };
    let refusal = start.refusal().await;
    assert!(refusal.contains("no mode missing"), "{refusal}");
}

/// A bare `--fork` outside any space is picked on a terminal and refused,
/// naming the flag that names it, without one. The checkout it is made in
/// decides no mode: the space picked may be another repository's.
#[tokio::test]
async fn a_fork_made_in_no_space_is_picked_or_refused() {
    let (temp, manager) = manager().await;
    let repo = local_machine(&manager, &temp).await;
    std::fs::write(
        repo.path.join(".shoal.toml"),
        "[modes.custom]\nworktree = false\n",
    )
    .unwrap();
    let mut start = Start {
        manager: &manager,
        launch: Launch {
            fork_from: Some(SpaceChoice::Current),
            mode: Some("custom".into()),
            branch: Some("child".into()),
            directory: Some(repo.path.clone()),
            ..Launch::default()
        },
        dialogue: terminal(Starts::Agent),
    };
    let OpenChoice::Space { purpose } = start.opened().await else {
        panic!("no space asked");
    };
    assert_eq!(purpose, SpacePurpose::Fork);
    start.dialogue.answers = Answers::Nothing;
    let refusal = start.refusal().await;
    assert!(refusal.contains("--parent"), "{refusal}");
}

/// The daemon places a settled start's agent by what the caller's terminal
/// reports: `--here` runs it in the caller, and a caller without a
/// terminal leaves it to the daemon.
#[tokio::test]
async fn a_settled_start_is_placed_by_its_callers_terminal() {
    let (temp, manager) = manager().await;
    let repo = local_machine(&manager, &temp).await;
    let mut start = Start {
        manager: &manager,
        launch: Launch {
            branch: Some("fix".into()),
            mode: Some(ModeName::DEFAULT),
            agent: Some("claude".into()),
            ..in_repository(&repo, temp.path())
        },
        dialogue: Dialogue::default(),
    };
    let detached = start.settled().await.placing;
    assert_eq!(detached.attach, None);
    start.dialogue.terminal = shoal_protocol::launches::placing::Terminal {
        here: true,
        attended: true,
        ..Default::default()
    };
    let here = start.settled().await.placing;
    assert_eq!(
        here.attach,
        Some(shoal_protocol::launches::placing::Attach::Here)
    );
    assert!(here.here && here.needs_this_machine, "{here:?}");
}

/// A scoped caller forks only a session its scope reaches, whatever space
/// it copies.
#[tokio::test]
async fn a_scoped_fork_of_a_space_outside_its_scope_is_refused() {
    let (temp, manager) = manager().await;
    let repo = local_machine(&manager, &temp).await;
    let create = |name: &str| {
        manager.create_workspace(&repo.id, name.into(), Some("main".into()), None, None)
    };
    let own = create("own").await.unwrap();
    let other = create("other").await.unwrap();
    let launch = Launch {
        copy: Some(SpaceChoice::Space(SpaceSelector::id(&own.id))),
        fork_from: Some(SpaceChoice::Space(SpaceSelector::id(&other.id))),
        directory: Some(temp.path().to_owned()),
        ..Launch::default()
    };
    let caller = crate::daemon::test_support::caller_in(&SpaceSelector::id(&own.id));
    let refused = (manager.spaces)
        .settle_launch(&*manager, launch, &Dialogue::default(), &caller)
        .await
        .unwrap_err();
    let refused = format!("{refused:#}");
    assert!(refused.contains("outside this space's scope"), "{refused}");
}

/// A copy made outside the copied workspace's repository takes the modes
/// that repository defines.
#[tokio::test]
async fn a_copy_takes_the_modes_of_the_copied_repository() {
    let (temp, manager) = manager().await;
    let repo = local_machine(&manager, &temp).await;
    std::fs::write(
        repo.path.join(".shoal.toml"),
        "[modes.custom]\nworktree = true\n",
    )
    .unwrap();
    let workspace =
        manager.create_workspace(&repo.id, "work".into(), Some("main".into()), None, None);
    let workspace = workspace.await.unwrap();
    let start = Start {
        manager: &manager,
        launch: Launch {
            copy: Some(SpaceChoice::Space(SpaceSelector::id(&workspace.id))),
            mode: Some("custom".into()),
            directory: Some(temp.path().to_owned()),
            ..Launch::default()
        },
        dialogue: Dialogue::default(),
    };
    assert_eq!(start.settled().await.mode, "custom");
}

/// A start in a workspace that links an issue prompts its agent with it, so
/// a caller that answers nothing, as `--json` does, still queues it.
#[tokio::test]
async fn a_start_in_a_workspace_on_an_issue_queues_whatever_its_caller_answers() {
    let (temp, manager) = manager().await;
    let repo = local_machine(&manager, &temp).await;
    let workspace =
        manager.create_workspace(&repo.id, "work".into(), Some("main".into()), None, None);
    let workspace = workspace.await.unwrap();
    let id = workspace.id.clone();
    (manager.store)
        .write(move |tx| {
            shoal_store::test_support::seeds::assigned_issue(
                tx,
                &id,
                "https://forge.example/team/repo/issues/1",
            )
        })
        .await
        .unwrap();
    let start = Start {
        manager: &manager,
        launch: Launch {
            in_workspace: Some(SpaceChoice::Space(SpaceSelector::id(&workspace.id))),
            mode: Some(ModeName::DEFAULT),
            agent: Some("claude".into()),
            target: None,
            ..in_repository(&repo, temp.path())
        },
        dialogue: Dialogue {
            terminal: shoal_protocol::launches::placing::Terminal {
                here: true,
                attended: true,
                ..Default::default()
            },
            ..Dialogue::default()
        },
    };
    let placing = start.settled().await.placing;
    assert!(!placing.now, "{placing:?}");
}

/// A setup starts in the setup mode, which nobody picks.
#[tokio::test]
async fn a_setup_takes_its_mode_without_a_picker() {
    let (temp, manager) = manager().await;
    local_machine(&manager, &temp).await;
    let start = Start {
        manager: &manager,
        launch: Launch {
            setup: Some(Setup::Config),
            agent: Some(Agent::from("claude")),
            directory: Some(temp.path().to_owned()),
            ..Launch::default()
        },
        dialogue: terminal(Starts::Agent),
    };
    assert_eq!(start.settled().await.mode, ModeName::SETUP);
}

/// A bare `--copy` from a scoped caller whose directory is in no workspace
/// copies the caller's own workspace.
#[tokio::test]
async fn a_scoped_bare_copy_takes_the_callers_own_workspace() {
    let (temp, manager) = manager().await;
    let repo = local_machine(&manager, &temp).await;
    let own = manager.create_workspace(&repo.id, "own".into(), Some("main".into()), None, None);
    let own = own.await.unwrap();
    let launch = Launch {
        copy: Some(SpaceChoice::Current),
        mode: Some(ModeName::DEFAULT),
        target: None,
        ..in_repository(&repo, temp.path())
    };
    let launch = Launch {
        directory: Some(temp.path().to_owned()),
        ..launch
    };
    let caller = crate::daemon::test_support::caller_in(&SpaceSelector::id(&own.id));
    let settled = (manager.spaces)
        .settle_launch(&*manager, launch, &Dialogue::default(), &caller)
        .await
        .unwrap();
    assert!(matches!(settled, Settling::Settled(_)), "{settled:?}");
}

/// A config setup runs under the global settings wherever it starts, so
/// a checkout that turns its agent off leaves it on.
#[tokio::test]
async fn a_config_setup_reads_the_global_settings_from_a_checkout() {
    let (temp, manager) = manager().await;
    let repo = local_machine(&manager, &temp).await;
    std::fs::write(
        repo.path.join(".shoal.toml"),
        "[agents.claude]\nenabled = false\n",
    )
    .unwrap();
    let start = Start {
        manager: &manager,
        launch: Launch {
            setup: Some(Setup::Config),
            agent: Some(Agent::from("claude")),
            directory: Some(repo.path.clone()),
            ..Launch::default()
        },
        dialogue: Dialogue::default(),
    };
    assert_eq!(start.settled().await.mode, ModeName::SETUP);
}

/// A mode the named repository lacks is refused before the copy picker,
/// since a picked copy leaves that repository's modes as they are.
#[tokio::test]
async fn a_named_repositorys_missing_mode_is_refused_before_the_copy_picker() {
    let (temp, manager) = manager().await;
    let repo = local_machine(&manager, &temp).await;
    let start = Start {
        manager: &manager,
        launch: Launch {
            mode: Some("missing".into()),
            copy: Some(SpaceChoice::Current),
            directory: Some(temp.path().to_owned()),
            ..in_repository(&repo, temp.path())
        },
        dialogue: terminal(Starts::Agent),
    };
    let refusal = start.refusal().await;
    assert!(refusal.contains("no mode missing"), "{refusal}");
}

/// A scoped caller whose directory is another workspace's worktree, which
/// its scope does not reach, copies its own workspace.
#[tokio::test]
async fn a_scoped_bare_copy_skips_a_worktree_outside_its_scope() {
    let (temp, manager) = manager().await;
    let repo = local_machine(&manager, &temp).await;
    let create = |name: &str| {
        manager.create_workspace(&repo.id, name.into(), Some("main".into()), None, None)
    };
    let own = create("own").await.unwrap();
    let other = create("other").await.unwrap();
    let launch = Launch {
        copy: Some(SpaceChoice::Current),
        mode: Some(ModeName::DEFAULT),
        target: None,
        ..in_repository(&repo, temp.path())
    };
    let launch = Launch {
        directory: Some(other.path.clone()),
        ..launch
    };
    let caller = crate::daemon::test_support::caller_in(&SpaceSelector::id(&own.id));
    let settled = (manager.spaces)
        .settle_launch(&*manager, launch, &Dialogue::default(), &caller)
        .await
        .unwrap();
    assert!(matches!(settled, Settling::Settled(_)), "{settled:?}");
}

/// A `--checkpoint` alone outside any workspace asks which workspace to
/// copy, as a bare `--copy` does.
#[tokio::test]
async fn a_checkpoint_alone_outside_a_workspace_picks_the_copy() {
    let (temp, manager) = manager().await;
    let repo = local_machine(&manager, &temp).await;
    let start = Start {
        manager: &manager,
        launch: Launch {
            checkpoint: Some(1.into()),
            mode: Some(ModeName::DEFAULT),
            directory: Some(temp.path().to_owned()),
            ..in_repository(&repo, temp.path())
        },
        dialogue: terminal(Starts::Agent),
    };
    let OpenChoice::Space { purpose } = start.opened().await else {
        panic!("no space asked");
    };
    assert_eq!(purpose, SpacePurpose::Copy);
}

/// A scoped caller's bare `--in` from a worktree its scope does not reach
/// passes authorization unresolved, and settling takes the caller's own
/// workspace.
#[tokio::test]
async fn a_scoped_bare_in_from_another_worktree_takes_the_callers_own() {
    let (temp, manager) = manager().await;
    let repo = local_machine(&manager, &temp).await;
    let create = |name: &str| {
        manager.create_workspace(&repo.id, name.into(), Some("main".into()), None, None)
    };
    let own = create("own").await.unwrap();
    let other = create("other").await.unwrap();
    let token = (manager.spaces)
        .issue_scope(&SpaceSelector::id(&own.id))
        .await
        .unwrap();
    let launch = Launch {
        in_workspace: Some(SpaceChoice::Current),
        mode: Some(ModeName::CHAT),
        directory: Some(other.path.clone()),
        ..Launch::default()
    };
    let mut method = crate::protocol::LaunchMethod::Settle {
        launch: Box::new(launch),
        dialogue: Dialogue::default(),
    };
    let caller = crate::daemon::scope::authorize(&manager, Some(&token), &mut method)
        .await
        .unwrap();
    let crate::protocol::LaunchMethod::Settle { launch, dialogue } = method else {
        unreachable!("the method stays a settle round");
    };
    let settled = (manager.spaces)
        .settle_launch(&*manager, *launch, &dialogue, &caller)
        .await
        .unwrap();
    assert!(matches!(settled, Settling::Settled(_)), "{settled:?}");
}

/// A chat's bare `--fork` outside any workspace forks the chat's own
/// session, as a command's target falls back to the caller's space.
#[tokio::test]
async fn a_chats_bare_fork_forks_its_own_session() {
    let (temp, manager) = manager().await;
    let repo = local_machine(&manager, &temp).await;
    let chat = crate::daemon::test_support::chat(&manager, "talk", "chat", Some(&repo), None).await;
    let launch = Launch {
        fork_from: Some(SpaceChoice::Current),
        mode: Some(ModeName::CHAT),
        directory: Some(temp.path().to_owned()),
        ..Launch::default()
    };
    let caller = crate::daemon::test_support::caller_in(&SpaceSelector::id(&chat.id));
    let refused = (manager.spaces)
        .settle_launch(&*manager, launch, &Dialogue::default(), &caller)
        .await
        .unwrap_err();
    // The chat's agent reported no session, so forking it is refused by name.
    let refused = format!("{refused:#}");
    assert!(
        refused.contains("in talk has not reported a session"),
        "{refused}"
    );
}

/// A scoped caller's own workspace and a workspace below it on `child`,
/// as that workspace's scoped caller.
async fn below_own(
    manager: &std::sync::Arc<Manager>,
    temp: &tempfile::TempDir,
) -> (Repository, crate::daemon::scope::Caller) {
    let repo = local_machine(manager, temp).await;
    let create = |name: &str| {
        manager.create_workspace(&repo.id, name.into(), Some("main".into()), None, None)
    };
    let own = create("own").await.unwrap();
    let child = create("child").await.unwrap();
    let (child_id, own_id) = (child.id.clone(), own.id.clone());
    (manager.store)
        .write(move |tx| shoal_store::test_support::seeds::parent(tx, &child_id, &own_id))
        .await
        .unwrap();
    let caller = crate::daemon::test_support::caller_in(&SpaceSelector::id(&own.id));
    (repo, caller)
}

/// A scoped caller's start on the branch of a workspace below it goes into
/// that workspace: the parent settling takes from the caller is no
/// `--parent`.
#[tokio::test]
async fn a_scoped_start_on_a_descendants_branch_goes_into_it() {
    let (temp, manager) = manager().await;
    let (repo, caller) = below_own(&manager, &temp).await;
    let launch = Launch {
        branch: Some("child".into()),
        mode: Some(ModeName::DEFAULT),
        ..in_repository(&repo, temp.path())
    };
    let dialogue = Dialogue {
        answers: Answers::Prompts,
        starts: Starts::Agent,
        ..Dialogue::default()
    };
    let settled = (manager.spaces)
        .settle_launch(&*manager, launch, &dialogue, &caller)
        .await
        .unwrap();
    assert!(matches!(settled, Settling::Settled(_)), "{settled:?}");
}

/// A scoped caller's creation on the branch of a workspace below it is
/// checked as the caller named it, without the parent settling inferred.
#[tokio::test]
async fn a_scoped_creation_on_a_descendants_branch_settles() {
    let (temp, manager) = manager().await;
    let (repo, caller) = below_own(&manager, &temp).await;
    let launch = Launch {
        branch: Some("child".into()),
        ..in_repository(&repo, temp.path())
    };
    let dialogue = Dialogue {
        answers: Answers::Prompts,
        starts: Starts::Workspace,
        ..Dialogue::default()
    };
    let settled = (manager.spaces)
        .settle_launch(&*manager, launch, &dialogue, &caller)
        .await
        .unwrap();
    assert!(matches!(settled, Settling::Settled(_)), "{settled:?}");
}

/// A chat hosted in a workspace's worktree forks its own session from
/// there: it sees the host workspace, which its scope does not reach.
#[tokio::test]
async fn a_hosted_chats_bare_fork_skips_its_host_workspace() {
    let (temp, manager) = manager().await;
    let repo = local_machine(&manager, &temp).await;
    let host = manager.create_workspace(&repo.id, "host".into(), Some("main".into()), None, None);
    let host = host.await.unwrap();
    let chat = manager
        .start_chat_in_workspace(
            &SpaceSelector::id(&host.id),
            "hosted".into(),
            "claude".into(),
            None,
        )
        .await
        .unwrap();
    let launch = Launch {
        fork_from: Some(SpaceChoice::Current),
        mode: Some(ModeName::CHAT),
        directory: Some(host.path.clone()),
        ..Launch::default()
    };
    let caller = crate::daemon::test_support::caller_in(&SpaceSelector::id(&chat.id));
    let refused = (manager.spaces)
        .settle_launch(&*manager, launch, &Dialogue::default(), &caller)
        .await
        .unwrap_err();
    // The chat runs no agent here, so forking it is refused by its name.
    let refused = format!("{refused:#}");
    assert!(refused.contains("hosted"), "{refused}");
}
