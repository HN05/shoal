use super::*;
use shoal_protocol::launches::SpaceChoice;

fn launch(target: Option<&str>, change: impl FnOnce(&mut Launch)) -> Launch {
    let mut launch = Launch {
        target: target.map(|target| target.parse().unwrap()),
        ..Default::default()
    };
    change(&mut launch);
    launch
}

fn in_workspace(change: impl FnOnce(&mut Launch)) -> Launch {
    launch(None, |launch| {
        launch.in_workspace = Some(SpaceChoice::Space("3".parse().unwrap()));
        change(launch);
    })
}

fn issue(number: &str) -> Option<ItemChoice> {
    Some(ItemChoice::Named(number.parse().unwrap()))
}

#[test]
fn a_start_refuses_flags_its_kind_of_space_cannot_use() {
    let chat = |launch: Launch| ensure_fits(&launch, (false, true), Some(&"plan".into()));
    let talk = launch(Some("repo"), |launch| {
        launch.issue = issue("7");
        launch.name = Some("talk".into());
    });
    chat(talk).unwrap();
    chat(launch(Some("repo"), |launch| {
        launch.now = true;
        launch.blockers = vec!["12".into()];
        launch.fork = Some("session".into());
        launch.disposable = true;
    }))
    .unwrap();
    let unfit = [
        (
            launch(Some("repo"), |l| l.branch = Some("topic".into())),
            "--branch",
        ),
        (
            launch(Some("repo"), |l| l.base = Some("main".into())),
            "--base",
        ),
        (
            launch(Some("repo"), |l| l.path = Some("/work/x".into())),
            "--path",
        ),
        (
            launch(Some("repo"), |l| l.skip_setup = true),
            "--skip-setup",
        ),
        (launch(Some("repo"), |l| l.replace = true), "--replace"),
    ];
    for (launch, flag) in unfit {
        let error = chat(launch).unwrap_err().to_string();
        assert!(
            error.starts_with(&format!("{flag} ")) && error.contains("without a worktree"),
            "{error}"
        );
    }
    let workspace = |launch: Launch| ensure_fits(&launch, (true, true), Some(&"worker".into()));
    workspace(launch(Some("repo"), |launch| {
        launch.branch = Some("topic".into());
        launch.base = Some("main".into());
    }))
    .unwrap();
    workspace(launch(Some("repo"), |l| {
        l.name = Some("Login retries".into())
    }))
    .unwrap();
}

#[test]
fn a_workspaces_worker_refuses_what_only_a_new_space_takes() {
    let worker = |launch: Launch| ensure_fits(&launch, (true, true), Some(&"worker".into()));
    worker(in_workspace(|launch| {
        launch.blockers = vec!["12".into()];
        launch.fork = Some("session".into());
    }))
    .unwrap();
    worker(in_workspace(|launch| launch.now = true)).unwrap();
    let error = worker(in_workspace(|launch| launch.issue = issue("7")))
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("shoal link i7 assigned --space s3"),
        "{error}"
    );
    let new_space = [
        (
            in_workspace(|l| l.parent = Some("2".parse().unwrap())),
            "--parent",
        ),
        (in_workspace(|l| l.name = Some("Login".into())), "--name"),
        (
            in_workspace(|l| l.priority = Some("urgent".parse().unwrap())),
            "--priority",
        ),
        (
            in_workspace(|l| l.target = Some("repo".parse().unwrap())),
            "<repository>",
        ),
    ];
    for (launch, flag) in new_space {
        let error = worker(launch).unwrap_err().to_string();
        assert!(error.starts_with(&format!("{flag} ")), "{error}");
    }
}

#[test]
fn a_start_in_a_workspace_refuses_what_no_role_takes_before_its_picker() {
    let current = |change: fn(&mut Launch)| {
        launch(None, |launch| {
            launch.in_workspace = Some(SpaceChoice::Current);
            change(launch);
        })
    };
    ensure_in_fits(&current(|launch| launch.mode = Some(ModeName::DEFAULT))).unwrap();
    let refused: [fn(&mut Launch); 5] = [
        |launch| launch.mode = Some(ModeName::ROOT),
        |launch| launch.target = Some("repo".parse().unwrap()),
        |launch| launch.repository = Some("repo".into()),
        |launch| launch.name = Some("Other".into()),
        |launch| {
            launch.mode = Some(ModeName::CHAT);
            launch.issue = issue("7");
        },
    ];
    for change in refused {
        let launch = current(change);
        assert!(ensure_in_fits(&launch).is_err(), "{launch:?}");
    }
    ensure_in_fits(&launch(Some("repo"), |l| l.mode = Some(ModeName::ROOT))).unwrap();
}

#[test]
fn a_chat_takes_a_positional_issue_as_its_issue() {
    let target = |positional: &str, repository: Option<&str>, issue: Option<ItemChoice>| {
        let mut start = launch(Some(positional), |l| {
            l.repository = repository.map(str::to_owned);
            l.issue = issue;
        });
        start.target = decide_arguments(&start)?;
        chat_target(&start)
    };
    let url = "https://forge.example/team/repo/issues/37";
    assert_eq!(
        target("37", Some("repo"), None).unwrap(),
        (Some("repo".into()), issue("37"))
    );
    assert_eq!(target(url, None, None).unwrap(), (None, issue(url)));
    assert_eq!(
        target("repo", None, Some(ItemChoice::Pick)).unwrap(),
        (Some("repo".into()), Some(ItemChoice::Pick))
    );
    assert_eq!(
        target("37", None, issue("38")).unwrap(),
        (Some("37".into()), issue("38"))
    );
    let error = target("https://forge.example/team/repo/pulls/4", None, None).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("a mode without a worktree starts on an issue"),
        "{error}"
    );
}

#[test]
fn a_copy_refuses_a_pr_or_branch_link_but_takes_an_issue() {
    let copy = |target: &str| {
        launch(Some(target), |launch| {
            launch.copy = Some(SpaceChoice::Space("4".parse().unwrap()));
        })
    };
    let fits = |launch: Launch| ensure_copy_fits(&launch).is_ok();
    assert!(fits(copy("repo")));
    assert!(fits(launch(
        Some("https://forge.example/o/r/issues/7"),
        |launch| {
            launch.copy = Some(SpaceChoice::Current);
        }
    )));
    assert!(!fits(copy("https://forge.example/o/r/pulls/8")));
    let branch = "https://forge.example/o/r/src/branch/feature";
    assert!(!fits(launch(Some(branch), |launch| {
        launch.checkpoint = Some("2".parse().unwrap());
    })));
    assert!(fits(launch(
        Some("https://forge.example/o/r/pulls/8"),
        |_| ()
    )));
}

#[test]
fn the_arguments_other_than_the_mode_decide_whether_they_need_a_worktree() {
    let fits =
        |target: &str, change: fn(&mut Launch)| fitting_worktree(&launch(Some(target), change));
    assert_eq!(fits("repo", |_| ()), None);
    assert_eq!(fits("https://forge.example/o/r/issues/7", |_| ()), None);
    let workspace = Some(true);
    assert_eq!(fits("repo", |l| l.branch = Some("topic".into())), workspace);
    assert_eq!(fits("repo", |l| l.base = Some("main".into())), workspace);
    assert_eq!(fits("https://forge.example/o/r/pulls/8", |_| ()), workspace);
    assert_eq!(fits("repo", |l| l.pr = issue("8")), workspace);
    assert_eq!(fits("repo", |l| l.replace = true), workspace);
    assert_eq!(fits("repo", |l| l.name = Some("talk".into())), None);
    assert_eq!(fits("repo", |l| l.now = true), None);
    assert_eq!(fits("repo", |l| l.blockers = vec!["12".into()]), None);
}

#[test]
fn a_start_names_a_pr_with_pr_or_a_link() {
    let named = |launch: Launch| named_pull(&launch).map(|pull| pull.to_string());
    let url = "https://forge.example/o/r/pulls/8";
    assert_eq!(
        named(launch(None, |l| l.pr = issue("8"))).as_deref(),
        Some("8")
    );
    assert_eq!(named(launch(Some(url), |_| ())).as_deref(), Some(url));
    assert_eq!(named(launch(Some("8"), |_| ())), None);
    let target = decide_arguments(&launch(Some("8"), |l| l.pr = issue("9"))).unwrap();
    assert_eq!(target, Some(StartTarget::Repository("8".into())));
}

#[test]
fn a_start_names_an_issue_with_issue_or_positionally() {
    let named = |launch: Launch| named_issue(&launch).unwrap().map(|issue| issue.to_string());
    let url = "https://forge.example/o/r/issues/7";
    let with_issue = launch(Some("repo"), |launch| launch.issue = issue("7"));
    assert_eq!(named(with_issue).as_deref(), Some("7"));
    assert_eq!(named(launch(Some("7"), |_| ())).as_deref(), Some("7"));
    assert_eq!(named(launch(Some(url), |_| ())).as_deref(), Some(url));
    assert_eq!(named(launch(Some("repo"), |_| ())), None);
    assert_eq!(
        named(launch(Some("https://forge.example/o/r/pulls/8"), |_| ())),
        None
    );
    let picked = launch(Some("repo"), |launch| launch.issue = Some(ItemChoice::Pick));
    assert_eq!(named(picked), None);
}

#[test]
fn a_numeric_positional_may_name_the_repository_whose_modes_apply() {
    let positional = |launch: Launch| positional_repository(&launch).map(str::to_owned);
    let branch = launch(Some("007"), |launch| launch.branch = Some("topic".into()));
    assert_eq!(positional(branch).as_deref(), Some("007"));
    assert_eq!(
        positional(launch(Some("repo"), |_| ())).as_deref(),
        Some("repo")
    );
    assert_eq!(
        positional(launch(Some("https://forge.example/o/r/issues/7"), |_| ())),
        None
    );
}

#[test]
fn a_start_names_its_repository_unless_it_gives_only_an_issue_number() {
    let names = |target: &str, branch: Option<&str>| {
        let launch = Launch {
            target: Some(target.parse().unwrap()),
            branch: branch.map(Into::into),
            ..Launch::default()
        };
        names_repository(&launch).unwrap()
    };

    assert!(!names("42", None));
    assert!(names("42", Some("fix")));
    assert!(names("my-project", None));
    assert!(names("https://github.com/team/project/issues/42", None));
    assert!(!names_repository(&Launch::default()).unwrap());
}

#[test]
fn a_number_names_an_issue_unless_another_argument_names_the_work() {
    for repository in [None, Some("repo".into())] {
        let start = launch(Some("8"), |l| l.repository = repository);
        assert_eq!(
            decide_arguments(&start).unwrap(),
            Some(StartTarget::Issue(ItemInput::Number(8)))
        );
    }
    for start in [
        launch(Some("8"), |l| l.branch = Some("topic".into())),
        launch(Some("8"), |l| l.issue = issue("9")),
        launch(Some("8"), |l| l.ci = issue("9")),
        launch(Some("8"), |l| {
            l.branch = Some("topic".into());
            l.issue = issue("9");
        }),
    ] {
        assert_eq!(
            decide_arguments(&start).unwrap(),
            Some(StartTarget::Repository("8".into()))
        );
    }
}

#[test]
fn a_ci_run_or_its_picker_names_the_work_alone() {
    let run = "https://forge.example/team/app/actions/runs/2765";
    let ci = |named: Option<&str>| match named {
        Some(named) => Some(ItemChoice::Named(named.parse().unwrap())),
        None => Some(ItemChoice::Pick),
    };
    for named in [Some(run), Some("2765"), None] {
        let alone = launch(None, |launch| launch.ci = ci(named));
        decide_arguments(&alone).unwrap();
    }
    let refused = [
        launch(None, |launch| {
            launch.ci = ci(Some(run));
            launch.branch = Some("fix".into());
        }),
        launch(None, |launch| {
            launch.ci = ci(None);
            launch.issue = issue("7");
        }),
        launch(Some("https://forge.example/team/app/pulls/3"), |launch| {
            launch.ci = ci(Some(run));
        }),
        launch(Some(run), |launch| launch.pr = issue("3")),
    ];
    for launch in refused {
        assert!(decide_arguments(&launch).is_err(), "{launch:?}");
    }
}

#[test]
fn a_branch_must_be_a_literal_git_branch_name() {
    let branched = |branch: &str| launch(None, |launch| launch.branch = Some(branch.into()));
    decide_arguments(&branched("fix/login")).unwrap();
    let error = decide_arguments(&branched("fix..login")).unwrap_err();
    assert!(
        error.to_string().contains("not a valid Git branch name"),
        "{error}"
    );
}

#[test]
fn a_workspace_at_a_commit_takes_its_base_and_nothing_that_names_a_branch() {
    let at_commit = |launch: Launch| ensure_fits(&launch, (true, false), Some(&"inspect".into()));
    at_commit(launch(Some("repo"), |launch| {
        launch.base = Some("v1.2".into());
        launch.name = Some("Audit".into());
    }))
    .unwrap();
    let named = [
        (
            launch(Some("repo"), |l| l.branch = Some("topic".into())),
            "--branch",
        ),
        (launch(Some("repo"), |l| l.issue = issue("7")), "--issue"),
        (launch(Some("37"), |_| {}), "an issue"),
        (launch(Some("repo"), |l| l.pr = issue("8")), "--pr"),
        (
            launch(Some("https://forge.example/o/r/pulls/8"), |_| {}),
            "a PR or branch link",
        ),
        (
            launch(Some("repo"), |l| l.path = Some("/work".into())),
            "--path",
        ),
    ];
    for (launch, flag) in named {
        let error = at_commit(launch).unwrap_err().to_string();
        assert!(
            error.starts_with(&format!("{flag} ")) && error.contains("mode inspect"),
            "{error}"
        );
    }
    // The worker of an existing workspace keeps that workspace's head.
    at_commit(in_workspace(|_| {})).unwrap();
}

fn writing(change: impl FnOnce(&mut Launch)) -> Launch {
    launch(None, |launch| {
        launch.write = Some("w12".parse().unwrap());
        change(launch);
    })
}

#[test]
fn a_start_that_writes_a_worktree_takes_an_issue_but_nothing_that_names_a_new_one() {
    let plain = writing(|_| {});
    decide_arguments(&plain).unwrap();
    decide_arguments(&writing(|launch| launch.issue = issue("7"))).unwrap();
    assert!(decides_space(&plain));
    assert!(!source::names_nothing(&plain));
    let refuses = |flag: &str, change: fn(&mut Launch)| {
        let error = decide_arguments(&writing(change)).unwrap_err().to_string();
        assert!(
            error.starts_with(&format!("{flag} does not apply")),
            "{error}"
        );
    };
    let forwarded = writing(|launch| {
        launch.repository = Some("https://forge.example/o/r".into());
        launch.forwarded = Some(Default::default());
    });
    decide_arguments(&forwarded).unwrap();
    refuses("--branch", |l| l.branch = Some("fix".into()));
    refuses("--base", |l| l.base = Some("main".into()));
    refuses("--repo", |l| l.repository = Some("app".into()));
    refuses("<repository>", |l| l.target = Some("app".parse().unwrap()));
    refuses("--disposable", |l| l.disposable = true);
    refuses("--skip-setup", |l| l.skip_setup = true);
}

#[test]
fn a_start_that_writes_a_worktree_needs_a_mode_that_opens_one_on_a_branch() {
    let fits = |shape| ensure_fits(&writing(|_| {}), shape, Some(&"mode".into()));
    fits((true, true)).unwrap();
    assert!(fits((false, true)).is_err());
    assert!(fits((true, false)).is_err());
}
