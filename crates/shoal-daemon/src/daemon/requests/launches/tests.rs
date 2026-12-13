use super::*;
use crate::daemon::test_support::manager;
use shoal_protocol::config::modes::ModeName;
use shoal_protocol::launches::{ItemChoice, Launch};

fn refused_starts() -> Vec<(Launch, &'static str)> {
    let start = |target: &str, change: fn(&mut Launch)| {
        let mut launch = Launch {
            target: Some(target.parse().unwrap()),
            ..Launch::default()
        };
        change(&mut launch);
        launch
    };
    let pull = "https://forge.example/team/app/pulls/4";
    let branch = "https://forge.example/team/app/src/branch/topic";
    vec![
        (
            start("app", |l| {
                l.repository = Some("other".into());
                l.machine = Some("missing".into());
            }),
            "positional repository",
        ),
        (
            start(pull, |l| {
                l.mode = Some(ModeName::REVIEW);
                l.branch = Some("topic".into());
            }),
            "cannot be combined with --branch",
        ),
        (
            start(branch, |l| l.issue = Some(ItemChoice::Pick)),
            "or --issue",
        ),
        (
            start(pull, |l| l.pr = Some(ItemChoice::Pick)),
            "name the PR once",
        ),
        (
            start(pull, |l| l.copy = Some(SpaceChoice::Current)),
            "a copy starts",
        ),
        (
            start(branch, |l| l.checkpoint = Some("2".parse().unwrap())),
            "a copy starts",
        ),
        (
            start(pull, |l| l.ci = Some(ItemChoice::Pick)),
            "positional link",
        ),
        (
            start("app", |l| {
                l.ci = Some(ItemChoice::Pick);
                l.branch = Some("bad..branch".into());
            }),
            "--branch cannot be combined with a CI run",
        ),
        (
            start("app", |l| l.branch = Some("bad..branch".into())),
            "not a valid Git branch name",
        ),
        (
            start("app", |l| l.in_workspace = Some(SpaceChoice::Current)),
            "--in starts the worker",
        ),
        (start("app", |l| l.mode = Some(ModeName::ROOT)), "space 0's"),
        (
            start("app", |l| l.mode = Some(ModeName::SYSTEM)),
            "system space's",
        ),
    ]
}

#[tokio::test]
async fn direct_launch_check_and_dialogue_refuse_the_same_arguments_before_placement() {
    let (_root, manager) = manager().await;
    let caller = Caller::root();
    for (launch, reason) in refused_starts() {
        let direct = LaunchMethod::Launch {
            launch: Box::new(launch.clone()),
        };
        let settle = LaunchMethod::Settle {
            launch: Box::new(launch.clone()),
            dialogue: Default::default(),
        };
        let refusal = handle(&manager, direct, caller, None)
            .await
            .err()
            .expect("launch refused");
        let message = format!("{refusal:#}");
        assert!(
            message.contains(reason),
            "{launch:?} expected {reason}, got {message}"
        );
        let dialogue = handle(&manager, settle, caller, None)
            .await
            .err()
            .expect("dialogue refused");
        let check = manager
            .spaces
            .check_launch(&*manager, launch, caller)
            .await
            .unwrap_err();
        assert_eq!(message, format!("{dialogue:#}"));
        assert_eq!(message, format!("{check:#}"));
    }
}
