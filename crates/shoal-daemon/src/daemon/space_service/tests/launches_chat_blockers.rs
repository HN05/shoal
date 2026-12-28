use crate::daemon::scope::Caller;
use shoal_protocol::protocol::LaunchAnswer;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use shoal_protocol::assignments::Done;
use shoal_protocol::launches::{ItemChoice, Launch, LaunchSource, StartTarget};
use shoal_protocol::model::QueueEntry;
use shoal_protocol::protocol::Launched;
use shoal_protocol::space_names::SpaceSelector;

use crate::daemon::{
    Manager,
    queued_starts::fake::STARTED,
    test_support::{commit, configure, git, manager, repository},
    workspace_files::Attacher,
};
use crate::forge::items::{link::LinkKind, reference::ItemInput};
use crate::model::{Relation, Repository};
use crate::state::BlockerKind;

/// A registered repository whose origin is a Forgejo forge where open issue
/// 41 blocks issue 42.
struct Forge {
    _root: tempfile::TempDir,
    manager: Arc<Manager>,
    repo: Repository,
    url: String,
    blocked: Arc<AtomicBool>,
    _server: shoal_forge::test_support::Server,
}

impl Forge {
    async fn new() -> Self {
        let (root, manager) = manager().await;
        let blocked = Arc::new(AtomicBool::new(true));
        let server = server(blocked.clone());
        let host = server.host.clone();
        configure(
            &manager,
            &format!(
                "[machine]\nmax_heavy_agents = 1000\n[machine.overload.disk]\nenabled = false\n\
                 [machine.forges.\"{host}\"]\ntype = \"forgejo\"\nuser_token = \"user\"\n\
                 [agents.profiles.claude]\ncommand = ['sh']\n"
            ),
        )
        .await;
        let url = format!("http://{host}/team/repo");
        let checkout = repository(root.path(), "repo");
        git(&checkout, &["remote", "add", "origin", &url]);
        let path = checkout.to_str().unwrap().into();
        let repo = (manager.repositories.register(path, None, None))
            .await
            .unwrap();
        Self {
            _root: root,
            manager,
            repo,
            url,
            blocked,
            _server: server,
        }
    }

    fn issue(&self, number: u64) -> String {
        format!("{}/issues/{number}", self.url)
    }

    /// Start `claude` in a plan chat of the repository, as `change` sets
    /// the rest of the launch.
    async fn start(&self, change: impl FnOnce(&mut Launch)) -> anyhow::Result<Launched> {
        let mut launch = Launch {
            target: Some(StartTarget::Repository(self.repo.id.to_string())),
            mode: Some("plan".into()),
            agent: Some("claude".into()),
            ..Launch::default()
        };
        change(&mut launch);
        let daemon = self.manager.daemon();
        (self.manager.spaces)
            .launch(&daemon, launch, LaunchSource::Manual, Caller::root())
            .await
            .and_then(LaunchAnswer::launched)
    }

    async fn assigned_workspace(&self) -> crate::model::Workspace {
        let workspace = self
            .manager
            .create_workspace(
                &self.repo.id,
                "worker".into(),
                Some("main".into()),
                None,
                None,
            )
            .await
            .unwrap();
        let id = workspace.id.clone();
        let issues = [self.issue(42), self.issue(43)];
        self.manager
            .store
            .write(move |tx| {
                for issue in issues {
                    shoal_links::issue::details::link(tx, &id, &issue);
                }
                Ok(())
            })
            .await
            .unwrap();
        workspace
    }

    async fn observe(
        &self,
        id: &shoal_ids::space_ids::SpaceId,
        number: u64,
        body: String,
        dependencies: Option<Vec<String>>,
    ) {
        let manager = &*self.manager;
        let issue = self.issue(number);
        let id = id.clone();
        let snapshot = serde_json::from_value(serde_json::json!({
            "comments": {}, "checks": {}, "conflict": null, "errors": {},
            "details": {"title": "Item", "body": body, "labels": [], "assignees": [], "blocked_by": dependencies},
        })).unwrap();
        manager
            .store
            .write(move |tx| {
                shoal_links::issue::details::link(tx, &id, &issue);
                shoal_links::wait::background::save_observation(tx, &id, &issue, &snapshot)
            })
            .await
            .unwrap();
        manager.poll_blockers().await.unwrap();
    }

    async fn entry(&self, launched: &Launched) -> QueueEntry {
        let id = &launched.entry.as_ref().unwrap().id;
        let entries = self.manager.agents.queue_entries(&*self.manager).await;
        (entries.unwrap().into_iter())
            .find(|entry| &entry.id == id)
            .unwrap()
    }
}

/// A Forgejo forge for `team/repo` with open issues 41 and 42, which 41
/// blocks, and open PR 7.
fn server(blocked: Arc<AtomicBool>) -> shoal_forge::test_support::Server {
    shoal_forge::test_support::Server::start(move |request| {
        let path = request.line.split(' ').nth(1).unwrap_or_default();
        let path = path.split_once('?').map_or(path, |(path, _)| path);
        let host = request.header("Host").unwrap_or_default().to_owned();
        let issue = |number: u64| {
            serde_json::json!({
                "number": number, "title": format!("Issue {number}"), "state": "open",
                "html_url": format!("http://{host}/team/repo/issues/{number}"), "labels": [],
                "repository": {"full_name": "team/repo"},
            })
        };
        let body = match path.strip_prefix("/api/v1/repos/team/repo/") {
            Some("issues/41") => issue(41),
            Some("issues/42") => issue(42),
            Some("issues/43") => issue(43),
            Some("issues/44") => issue(44),
            Some("issues/43/dependencies") => serde_json::json!([issue(44)]),
            Some("issues/42/dependencies") if blocked.load(Ordering::SeqCst) => {
                serde_json::json!([issue(41)])
            }
            Some("issues/42/comments") => serde_json::json!([]),
            Some("pulls/7") => serde_json::json!({
                "number": 7, "title": "Fix", "state": "open", "merged": false, "draft": false,
                "html_url": format!("http://{host}/team/repo/pulls/7"),
                "head": {"ref": "fix", "sha": "c0ffee", "repo": {"full_name": "team/repo"}},
                "base": {"ref": "main"}, "labels": [],
            }),
            Some(dependencies) if dependencies.ends_with("/dependencies") => serde_json::json!([]),
            _ => return (404, Vec::new(), Vec::new()),
        };
        (200, Vec::new(), body.to_string().into())
    })
}

#[tokio::test]
async fn a_coordinator_waits_for_issue_blockers_even_with_a_task() {
    let forge = Forge::new().await;
    // Each chat shares the issue with those started before it.
    let on_issue = |launch: &mut Launch| {
        launch.issue = Some(ItemChoice::Named("42".parse().unwrap()));
        launch.mode = Some("coordinate".into());
        launch.claim = shoal_protocol::links::issue::Claim::Shared;
    };

    let planned = forge
        .start(|launch| {
            on_issue(launch);
            launch.blockers = vec!["pr7".into()];
        })
        .await
        .unwrap();
    let mut expected = forge.entry(&planned).await.blockers;
    expected.sort();
    assert_eq!(
        expected,
        [forge.issue(41), format!("{}/pulls/7", forge.url)]
    );
    let prompted = forge
        .start(|launch| {
            on_issue(launch);
            launch.name = Some("prompted".into());
            launch.prompt = Some("Sketch the API".into());
            launch.blockers = vec!["pr7".into()];
        })
        .await
        .unwrap();
    let mut entry = forge.entry(&prompted).await;
    entry.blockers.sort();
    assert_eq!(entry.blockers, expected);
    let start = crate::daemon::test_support::planned_start(&forge.manager, &entry.id).await;
    assert_eq!(start.launch.issue.unwrap().url.to_string(), forge.issue(42));
    assert_eq!(start.launch.prompt.as_deref(), Some("Sketch the API"));
    let tasked = forge.start(|launch| {
        on_issue(launch);
        launch.name = Some("tasked".into());
        launch.task = vec!["Sketch the API".into()];
    });
    assert_eq!(
        forge.entry(&tasked.await.unwrap()).await.blockers,
        [forge.issue(41)]
    );
    let now = forge.start(|launch| {
        on_issue(launch);
        launch.name = Some("now".into());
        launch.prompt = Some("Sketch the API".into());
        launch.now = true;
    });
    assert!(forge.entry(&now.await.unwrap()).await.blockers.is_empty());
}

#[tokio::test]
async fn planning_and_discussion_leave_implementation_to_the_coordinator() {
    use shoal_runner::daemon::Assignments;
    let forge = Forge::new().await;
    let on_issue = |launch: &mut Launch| {
        launch.issue = Some(ItemChoice::Named("42".parse().unwrap()));
        launch.blockers = vec!["pr7".into()];
    };
    let chat = forge
        .start(|launch| {
            on_issue(launch);
            launch.mode = Some("chat".into());
        })
        .await
        .unwrap();
    assert_eq!(
        forge.entry(&chat).await.blockers,
        [format!("{}/pulls/7", forge.url)]
    );
    assert!(forge.manager.owned_issues().await.unwrap().is_empty());
    let plan = forge.start(on_issue).await.unwrap();
    assert_eq!(
        forge.entry(&plan).await.blockers,
        forge.entry(&chat).await.blockers
    );
    assert_eq!(
        forge.manager.owned_issues().await.unwrap(),
        [forge.issue(42).parse().unwrap()].into()
    );
    let error = forge.start(on_issue).await.unwrap_err();
    assert_eq!(
        shoal_core::refusal::Reason::of(&error),
        Some(shoal_core::refusal::Reason::IssueWorked)
    );
    let worker = forge
        .start(|launch| {
            on_issue(launch);
            launch.mode = Some("coordinate".into());
        })
        .await
        .unwrap();
    assert_eq!(forge.entry(&worker).await.blockers.len(), 2);
}

#[tokio::test]
async fn a_pr_named_by_number_blocks_in_the_launchs_repository() {
    let forge = Forge::new().await;

    let planned = forge.start(|launch| launch.blockers = vec!["pr7".into()]);

    let entry = forge.entry(&planned.await.unwrap()).await;
    assert_eq!(entry.blockers, [format!("{}/pulls/7", forge.url)]);
}

#[tokio::test]
async fn a_pending_worktree_keeps_the_checkout_modes_issue_blockers() {
    let forge = Forge::new().await;
    std::fs::write(
        forge.repo.path.join(".shoal.toml"),
        "[modes.fix]\nworktree = true\nimplements = true\n",
    )
    .unwrap();
    let start = forge
        .start(|launch| {
            launch.mode = Some("fix".into());
            launch.issue = Some(ItemChoice::Named("42".parse().unwrap()));
        })
        .await
        .unwrap();
    assert!(start.space.worktree().unwrap().checkout.is_pending());
    let issue = forge.issue(41);
    let manager = &*forge.manager;
    let poll = async || {
        manager
            .links
            .poll_linked_item_activity(manager)
            .await
            .unwrap();
        manager.poll_blockers().await.unwrap();
    };
    poll().await;
    let entry = forge.entry(&start).await;
    assert!(entry.blockers.contains(&issue), "{entry:?}");
    forge.blocked.store(false, Ordering::SeqCst);
    poll().await;
    let entry = forge.entry(&start).await;
    assert!(!entry.blockers.contains(&issue), "{entry:?}");
}

/// An issue start in `mode`, and whether it opened a worktree.
async fn started_on_issue(
    forge: &Forge,
    mode: &str,
    change: impl FnOnce(&mut Launch),
) -> (Launched, bool) {
    let started = forge.start(|launch| {
        launch.mode = Some(mode.into());
        launch.issue = Some(ItemChoice::Named("43".parse().unwrap()));
        launch.claim = shoal_protocol::links::issue::Claim::Shared;
        change(launch);
    });
    let started = started.await.unwrap();
    let opened = started.space.worktree().is_some();
    (started, opened)
}

/// Start a tracked agent in `space`; it runs while the returned execution
/// lives.
async fn run_agent(
    manager: &Manager,
    space: &crate::model::Space,
) -> crate::daemon::executions::StartedExecution {
    let execution = (manager.agents)
        .begin_agent_execution(manager, space.id.as_str())
        .await
        .unwrap();
    let agent = shoal_protocol::executions::TrackedAgent::named("claude");
    (manager.agents)
        .track_agent(
            manager,
            &execution.plan.id,
            &agent,
            &space.id,
            &space.name,
            false,
            std::time::Duration::ZERO,
        )
        .await;
    execution
}

#[tokio::test]
async fn a_worker_starts_on_its_issue_in_the_checkout_and_adds_its_own_worktree() {
    use crate::protocol::{CreationOptions, WorktreeStart};
    let forge = Forge::new().await;
    git(&forge.repo.path, &["branch", "release"]);
    let (started, opened) = started_on_issue(&forge, "worker", |launch| {
        launch.base = Some("release".into());
    })
    .await;
    assert!(!opened, "{:?}", started.space);
    assert_eq!(
        started.space.links.issues[0].url.to_string(),
        forge.issue(43)
    );
    let _agent = run_agent(&forge.manager, &started.space).await;

    let added = shoal_spaces::workspace::added::AddedWorktree {
        repository: None,
        sent_from: None,
        linked_from: None,
        start: WorktreeStart::Branch {
            branch: Some("fix/43".into()),
            base: None,
        },
        path: None,
        git_profile: None,
        issue: None,
        options: CreationOptions::default(),
    };
    let selector = SpaceSelector::id(&started.space.id);
    let added = (forge.manager.spaces)
        .add_worktree_for(
            &forge.manager.daemon(),
            Some(&selector),
            added,
            None,
            Caller::root(),
        )
        .await
        .unwrap();
    assert_eq!(added.workspace.id, started.space.id);
    let branch = added.workspace.branch().unwrap();
    assert_eq!(branch.as_str(), "fix/43");
    let base = added.workspace.checkout.base_ref();
    assert_eq!(base, Some("refs/heads/release"));
}

#[tokio::test]
async fn a_worker_on_a_base_space_without_a_branch_waits_for_it_with_its_worktree() {
    use crate::model::PreparationWait;
    let forge = Forge::new().await;
    let base = forge.start(|launch| launch.mode = Some("chat".into()));
    let base = base.await.unwrap().space;
    let (started, opened) = started_on_issue(&forge, "worker", |launch| {
        // Issue 43's own blocker would be named before the base.
        launch.issue = Some(ItemChoice::Named("44".parse().unwrap()));
        launch.base = Some(shoal_selectors::Selector::from(base.number).to_string());
    })
    .await;
    assert!(opened, "{:?}", started.space);
    let waits = Some(PreparationWait::Base {
        space: base.name.to_string(),
    });
    assert_eq!(started.space.worktree().unwrap().preparation_waits, waits);

    let forge = Forge::new().await;
    let base = Some("main".into());
    let ready = (forge.manager)
        .create_workspace(&forge.repo.id, "ready".into(), base, None, None)
        .await
        .unwrap();
    let (started, opened) = started_on_issue(&forge, "worker", |launch| {
        launch.base = Some(shoal_selectors::Selector::from(ready.number).to_string());
    })
    .await;
    assert!(!opened, "{:?}", started.space);
}

#[tokio::test]
async fn a_mode_that_opens_its_worktree_at_start_names_it_after_the_issue() {
    let forge = Forge::new().await;
    std::fs::write(
        forge.repo.path.join(".shoal.toml"),
        "[modes.worker]\nworktree = true\n",
    )
    .unwrap();
    let (started, opened) = started_on_issue(&forge, "worker", |_| ()).await;
    assert!(opened);
    let branch = started.space.worktree().unwrap().branch().unwrap();
    assert!(branch.as_str().contains("43"), "{branch}");
}

#[tokio::test]
async fn an_issue_start_that_says_how_to_open_the_worktree_opens_it() {
    let forge = Forge::new().await;
    let (_, opened) = started_on_issue(&forge, "worker", |launch| {
        launch.branch = Some("typed".into());
    })
    .await;
    assert!(opened, "--branch");

    let forge = Forge::new().await;
    let (_, opened) = started_on_issue(&forge, "worker", |launch| {
        launch.skip_setup = true;
    })
    .await;
    assert!(opened, "--skip-setup");
}

#[tokio::test]
async fn a_global_markdown_mode_can_start_on_an_issue_and_in_an_assigned_workspace() {
    use shoal_protocol::launches::SpaceChoice;
    let forge = Forge::new().await;
    shoal_core::test_support::write_beside_global_config(
        &forge.manager.paths,
        "modes/triage.md",
        "Check the issue.",
    );
    let new = forge
        .start(|launch| {
            launch.mode = Some("triage".into());
            launch.issue = Some(ItemChoice::Named("42".parse().unwrap()));
            launch.blockers = vec!["pr7".into()];
        })
        .await
        .unwrap();
    let space = forge
        .manager
        .spaces
        .space_by_id(&new.space.id)
        .await
        .unwrap();
    assert!(space.links.issues.is_empty(), "{:?}", space.links.issues);
    assert_eq!(space.links.subject.unwrap().to_string(), forge.issue(42));
    let workspace = forge.assigned_workspace().await;
    let worker = forge
        .start(|launch| {
            launch.target = None;
            launch.in_workspace = Some(SpaceChoice::Space(SpaceSelector::id(&workspace.id)));
            launch.mode = Some("triage".into());
        })
        .await
        .unwrap();
    assert_eq!(worker.entry.unwrap().blockers, Vec::<String>::new());
}

#[tokio::test]
async fn a_queued_worker_starts_when_one_assignment_clears() {
    use shoal_protocol::launches::SpaceChoice;
    let forge = Forge::new().await;
    let manager = &*forge.manager;
    let workspace = forge.assigned_workspace().await;
    let worker = forge
        .start(|launch| {
            launch.target = None;
            launch.in_workspace = Some(SpaceChoice::Space(SpaceSelector::id(&workspace.id)));
            launch.mode = Some(crate::config::modes::ModeName::DEFAULT);
        })
        .await
        .unwrap();
    let entry = worker.entry.unwrap();
    let mut blockers = entry.blockers;
    blockers.sort();
    assert_eq!(blockers, [forge.issue(41), forge.issue(44)]);
    let cleared = shoal_daemon_base::blockers::Lookup::Cleared("it closed".into());
    let lookups = [((BlockerKind::Issue, forge.issue(41)), cleared)].into();
    manager
        .agents
        .forget_cleared_launch_blockers(&lookups)
        .await
        .unwrap();
    manager.agents.dispatch_queue(manager).await.unwrap();
    let started = STARTED.lock().unwrap().clone();
    assert!(started.iter().any(|(id, _)| *id == entry.id), "{started:?}");
}

#[tokio::test]
async fn a_chat_waits_for_the_issue_it_names_until_it_closes() {
    let forge = Forge::new().await;

    let planned = forge.start(|launch| launch.blockers = vec!["i41".into()]);
    let planned = planned.await.unwrap();

    let entry = forge.entry(&planned).await;
    assert_eq!(entry.blockers, [forge.issue(41)]);
    let cleared = shoal_daemon_base::blockers::Lookup::Cleared("it closed".into());
    let lookups = [((BlockerKind::Issue, forge.issue(41)), cleared)].into();
    (forge.manager.agents)
        .forget_cleared_launch_blockers(&lookups)
        .await
        .unwrap();
    forge
        .manager
        .agents
        .dispatch_queue(&*forge.manager)
        .await
        .unwrap();
    let started = STARTED.lock().unwrap().clone();
    assert!(started.iter().any(|(id, _)| *id == entry.id));
}

#[tokio::test]
async fn a_chat_without_a_repository_names_an_issue_blocker_by_its_url() {
    let forge = Forge::new().await;
    let master = |blocker: String| {
        forge.start(move |launch| {
            launch.target = None;
            launch.mode = Some("orchestrate".into());
            launch.blockers = vec![blocker];
        })
    };

    let error = master("i41".into()).await.unwrap_err();
    assert!(format!("{error:#}").contains("with its URL"), "{error:#}");
    let master = master(forge.issue(41)).await.unwrap();

    assert_eq!(master.space.repository_id().cloned(), None);
    assert_eq!(forge.entry(&master).await.blockers, [forge.issue(41)]);
}

#[tokio::test]
async fn a_chat_without_a_repository_starts_once_a_workspace_linking_its_issue_is_done() {
    let forge = Forge::new().await;
    let manager = &forge.manager;
    // The forge serves no Git, so the worktree starts from the local main.
    let base = Some("main".to_owned());
    let fix = (manager.create_workspace(&forge.repo.id, "fix".into(), base, None, None))
        .await
        .unwrap();
    let fixing = SpaceSelector::id(&fix.id);
    let issue = ItemInput::Url(forge.issue(41).parse().unwrap());
    (manager.links)
        .link_item(
            &**manager,
            &fixing,
            LinkKind::Issue,
            &issue,
            Relation::Assigned,
            None,
            shoal_protocol::links::issue::Claim::Sole,
            Caller::root(),
        )
        .await
        .unwrap();
    let master = forge.start(|launch| {
        launch.target = None;
        launch.mode = Some("orchestrate".into());
        launch.blockers = vec![forge.issue(41)];
    });
    let entry = forge.entry(&master.await.unwrap()).await;
    assert_eq!(entry.blockers, [format!("fix ({})", forge.issue(41))]);

    (manager.spaces)
        .mark_space_done(&**manager, &fixing, Done::default(), &Attacher::User)
        .await
        .unwrap();
    manager.agents.dispatch_queue(&**manager).await.unwrap();
    let started = STARTED.lock().unwrap().clone();
    assert!(started.iter().any(|(id, _)| *id == entry.id));
}

#[tokio::test]
async fn a_chat_without_a_repository_starts_once_work_of_two_repositories_is_done() {
    use crate::daemon::agent_service::tests::queue::{create, register};
    let (temp, manager) = manager().await;
    configure(
        &manager,
        "[machine]\nmax_heavy_agents = 1000\n[machine.overload.disk]\nenabled = false\n\
         [agents.profiles.claude]\ncommand = ['sh']\n",
    )
    .await;
    let api = create(&manager, &register(&manager, &temp, "api").await, "api").await;
    let web = create(&manager, &register(&manager, &temp, "web").await, "web").await;
    let launch = Launch {
        mode: Some("orchestrate".into()),
        agent: Some("claude".into()),
        blockers: vec![api.id.to_string(), web.id.to_string()],
        ..Launch::default()
    };
    let daemon = manager.daemon();
    let launched = (manager.spaces)
        .launch(&daemon, launch, LaunchSource::Manual, Caller::root())
        .await
        .and_then(LaunchAnswer::launched)
        .unwrap();
    let entry = launched.entry.unwrap();
    assert_eq!(
        entry.blockers,
        [format!("api ({})", api.id), format!("web ({})", web.id)]
    );

    for done in [&api, &web] {
        // Each repository's initial commit is the same.
        std::fs::write(done.path.join("own"), done.name.as_str()).unwrap();
        commit(&done.path, "own");
        (manager.spaces)
            .mark_space_done(
                &*manager,
                &SpaceSelector::id(&done.id),
                Done::default(),
                &Attacher::User,
            )
            .await
            .unwrap();
    }
    // Their histories are unrelated, so nothing compares them.
    manager.agents.dispatch_queue(&*manager).await.unwrap();
    let started = STARTED.lock().unwrap().clone();
    assert!(started.iter().any(|(id, _)| *id == entry.id));
    manager.agents.queue_entries(&*manager).await.unwrap();
}

/// A start that names neither its mode nor its repository leaves a bare
/// issue number to the repository a picker chooses, before which its check
/// refuses nothing.
#[tokio::test]
async fn a_check_leaves_a_numbered_blocker_to_the_repository_a_picker_chooses() {
    let (_temp, manager) = manager().await;
    let launch = Launch {
        blockers: vec!["i41".into()],
        ..Launch::default()
    };

    let checked = (manager.spaces)
        .check_launch(&*manager, launch, Caller::root())
        .await;

    assert!(checked.unwrap().is_none());
}

#[tokio::test]
async fn dependency_edits_replace_only_the_automatic_blockers_of_a_queued_agent() {
    let forge = Forge::new().await;
    let start = forge
        .start(|launch| {
            launch.mode = Some("coordinate".into());
            launch.issue = Some(ItemChoice::Named("42".parse().unwrap()));
            launch.blockers = vec!["pr7".into()];
        })
        .await
        .unwrap();
    let id = &start.space.id;
    let named = format!("{}/pulls/7", forge.url);
    let mut original = forge.entry(&start).await.blockers;
    original.sort();
    assert_eq!(original, [forge.issue(41), named.clone()]);
    forge.observe(id, 42, String::new(), None).await;
    let mut unknown = forge.entry(&start).await.blockers;
    unknown.sort();
    assert_eq!(unknown, original);
    forge.observe(id, 42, String::new(), Some(Vec::new())).await;
    assert_eq!(forge.entry(&start).await.blockers, [named.as_str()]);
    forge
        .observe(id, 42, String::new(), Some(vec![forge.issue(44)]))
        .await;
    let mut changed = forge.entry(&start).await.blockers;
    changed.sort();
    assert_eq!(changed, [forge.issue(44), named]);
}

#[tokio::test]
async fn a_coordinator_sleeps_until_one_assignment_can_proceed() {
    let forge = Forge::new().await;
    let manager = &*forge.manager;
    let started = forge
        .start(|launch| {
            launch.mode = Some("coordinate".into());
            launch.issue = Some(ItemChoice::Named("42".parse().unwrap()));
            launch.now = true;
        })
        .await
        .unwrap();
    let id = &started.space.id;
    let due = async || {
        manager
            .agents
            .restore_of_blocked(manager, id)
            .await
            .unwrap()
            .due()
    };
    forge
        .observe(id, 42, String::new(), Some(vec![forge.issue(41)]))
        .await;
    assert!(manager.spaces.space_blocked(id).await.unwrap());
    assert!(!due().await);
    forge.observe(id, 43, String::new(), Some(Vec::new())).await;
    assert!(due().await);
    let body = format!(
        "<!-- shoal:blocked-by -->\n- {}/pulls/7\n<!-- /shoal:blocked-by -->",
        forge.url
    );
    forge.observe(id, 43, body, Some(Vec::new())).await;
    assert!(!due().await);
    forge.observe(id, 42, String::new(), Some(Vec::new())).await;
    assert!(due().await);
}

#[tokio::test]
async fn a_chat_can_replace_an_inherited_dependency_without_changing_the_issue() {
    use shoal_protocol::protocol::SpaceChange;
    let forge = Forge::new().await;
    let manager = &*forge.manager;
    let start = forge
        .start(|launch| {
            launch.mode = Some("coordinate".into());
            launch.issue = Some(ItemChoice::Named("42".parse().unwrap()));
            launch.blockers = vec!["pr7".into()];
        })
        .await
        .unwrap();
    let id = &start.space.id;
    let selector = SpaceSelector::id(id);
    let set = async |change| {
        manager
            .spaces
            .set_space(manager, Caller::root(), &selector, change)
            .await
    };
    let mut change = SpaceChange {
        remove_blocker: vec!["i41".into(), "i44".into()],
        add_blocker: vec!["i43".into()],
        ..Default::default()
    };
    let original = forge.entry(&start).await;
    assert!(set(change.clone()).await.is_err());
    assert_eq!(forge.entry(&start).await.blockers, original.blockers);
    change.remove_blocker.pop();
    set(change).await.unwrap();
    forge
        .observe(id, 42, String::new(), Some(vec![forge.issue(41)]))
        .await;
    let mut blockers = forge.entry(&start).await.blockers;
    blockers.sort();
    assert_eq!(
        blockers,
        [forge.issue(43), format!("{}/pulls/7", forge.url)]
    );
    assert!(forge.blocked.load(Ordering::SeqCst));
    let progress = manager
        .spaces
        .space_progress(&selector)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(progress.blockers.len(), 2);
    let remove = shoal_protocol::progress::ProgressChange::RemoveBlocker {
        blocker: shoal_protocol::progress::Blocker::Pr(
            format!("{}/pulls/7", forge.url).parse().unwrap(),
        ),
        step: None,
    };
    manager
        .spaces
        .set_progress(manager, &selector, remove)
        .await
        .unwrap();
    let held = forge.entry(&start).await;
    assert_eq!(held.blockers, [forge.issue(43)]);
    assert_eq!(held.id, original.id);
    set(SpaceChange {
        remove_blocker: vec!["i43".into()],
        ..Default::default()
    })
    .await
    .unwrap();
    assert!(forge.entry(&start).await.blockers.is_empty());
}
