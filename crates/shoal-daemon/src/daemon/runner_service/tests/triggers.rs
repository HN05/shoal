//! Triggers across the daemon's subsystems: a scoped caller's run, which
//! its `triggers` permission decides and the launch `shoal start` uses
//! starts, and the issues spaces work on and wait for, which
//! `unowned_issue` triggers read.
use crate::daemon::scope::Access;
use std::sync::Arc;

use shoal_forge_types::items::reference::ItemRef;
use shoal_protocol::{
    assignments::Done,
    files::Attacher,
    progress::{Blocker, ProgressChange},
    space_names::SpaceSelector,
    triggers::{Fired, RunOrigin, RunOutcome},
};
use shoal_runner::daemon::{Assignments, Blockers, Daemon};
use shoal_store::test_support::seeds;

use crate::{
    daemon::{
        Manager,
        approvals::Undecided,
        scope::Caller,
        test_support::{chat, manager, repository},
    },
    model::Repository,
    protocol::ItemContext,
};

const HOURLY: &str = "[triggers.check]\non = 'timer'\nevery = '1h'\nmode = 'chat'\n\
                      agent = 'claude'\ntask = 'Check since {{ previous_at }}'\n";

/// A manager with a registered repository whose local config defines
/// `triggers`.
async fn with_triggers(triggers: &str) -> (tempfile::TempDir, Arc<Manager>, Repository) {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = (manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None))
    .await
    .unwrap();
    (manager.write_local_config(&repo.id, Some(triggers.into())))
        .await
        .unwrap();
    (temp, manager, repo)
}

/// How many runs the repository's trigger `name` recorded.
async fn run_count(manager: &Manager, repo: &Repository, name: &str) -> i64 {
    let (scope, name) = (repo.id.to_string(), name.to_owned());
    manager
        .store
        .read(move |tx| {
            let count = tx.query_row(
                "SELECT COUNT(*) FROM trigger_runs WHERE scope=?1 AND name=?2",
                rusqlite::params![scope, name],
                |row| row.get(0),
            )?;
            Ok(count)
        })
        .await
        .unwrap()
}

#[tokio::test]
async fn a_scoped_run_follows_the_triggers_permission() {
    let (_temp, manager, repo) = with_triggers(HOURLY).await;
    let agent = chat(&manager, "agent", "chat", Some(&repo), None).await;
    let caller = Caller {
        space_id: agent.id.clone(),
        execution: None,
        granted: None,
        access: Access::Full,
        vouched: None,
    };
    let context = || Some(ItemContext::Checkout(repo.id.clone()));
    let daemon: Arc<dyn Daemon> = manager.clone();

    // The built-in modes propose it: an approval request, and no run.
    let error = (manager.runner)
        .run_trigger(&daemon, context(), "check", None, &caller)
        .await
        .unwrap_err();
    assert!(error.downcast_ref::<Undecided>().is_some(), "{error:#}");
    assert_eq!(run_count(&manager, &repo, "check").await, 0);

    let config = format!("{HOURLY}[permissions]\ntriggers = 'direct'\n");
    (manager.write_local_config(&repo.id, Some(config)))
        .await
        .unwrap();
    let fired = (manager.runner)
        .run_trigger(&daemon, context(), "check", None, &caller)
        .await
        .unwrap();
    let [Fired::Ran { run }] = &fired[..] else {
        panic!("{fired:?}");
    };
    assert_eq!(
        (run.outcome, run.origin),
        (RunOutcome::Started, RunOrigin::Manual)
    );
    // The launch opened the chat the run names.
    let chats = manager.spaces.chats().await.unwrap();
    assert!(
        chats
            .iter()
            .any(|chat| Some(&chat.id) == run.space_id.as_ref())
    );
}

#[tokio::test]
async fn an_issue_is_worked_on_until_its_space_is_done_and_waited_for_by_blockers() {
    let (_temp, manager, repo) = with_triggers("").await;
    let issue = |number: u32| format!("https://github.com/team/repo/issues/{number}");
    let fixing = (manager.create_workspace(&repo.id, "fixing".into(), None, None, None))
        .await
        .unwrap();
    let finished = (manager.create_workspace(&repo.id, "finished".into(), None, None, None))
        .await
        .unwrap();
    let planning = chat(&manager, "planning", "chat", Some(&repo), None).await;
    let assigned = [
        (fixing.id.clone(), issue(1)),
        (finished.id.clone(), issue(2)),
        (planning.id.clone(), issue(3)),
    ];
    (manager.store)
        .write(move |tx| {
            for (space, url) in &assigned {
                seeds::assigned_issue(tx, space, url)?;
            }
            Ok(())
        })
        .await
        .unwrap();
    let done = SpaceSelector::id(&finished.id);
    (manager
        .spaces
        .mark_space_done(&*manager, &done, Done::default(), &Attacher::User))
    .await
    .unwrap();
    let block = ProgressChange::AddBlocker {
        blocker: Blocker::Issue(issue(4).parse().unwrap()),
        step: None,
        reason: "main is broken".into(),
        issue: None,
    };
    let blocked = SpaceSelector::id(&planning.id);
    (manager.spaces.set_progress(&*manager, &blocked, block))
        .await
        .unwrap();

    let in_work = Assignments::assigned_issues(&*manager).await.unwrap();
    let blocking = Blockers::blocking_issues(&*manager).await.unwrap();

    let url = |number| issue(number).parse::<ItemRef>().unwrap();
    assert_eq!(in_work, [url(1), url(3)].into());
    assert_eq!(blocking, [(url(4), vec![planning.id.clone()])].into());
}
