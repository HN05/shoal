use crate::follow_ups::{FollowUp, FollowUps};
use crate::model::Completion;
use crate::model::HandedBack;
use crate::spaces::done::*;
use crate::stand_in::Fixture;
use crate::stand_in::saved_records::FinishedAgents;
use anyhow::Result;
use shoal_core::test_support::{install_hook_script, repository};
use shoal_daemon_base::claims::ClaimMode;
use shoal_daemon_base::claims::{ClaimKind, Wanted};
use shoal_daemon_base::foreign_follow_ups::ForeignFollowUps;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::assignments::Done;
use shoal_protocol::space_names::SpaceSelector;
use shoal_store::kinds::Kind as _;
use shoal_store::space_records::SpaceKind;
use shoal_store::test_support::refusals::{self, Changes, Refusal};

use crate::model::Workspace;
use crate::workspace_files::Attacher;
use std::fs;

async fn fixture() -> (Fixture, Workspace) {
    let manager = Fixture::new().await;
    let root = &manager.root;
    let path = repository(root.path(), "repo");
    let repo = manager
        .register_repository(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "finished".into(), None, None, None)
        .await
        .unwrap();
    (manager, workspace)
}

#[tokio::test]
async fn completion_without_a_hook_allows_concurrent_resource_hooks() {
    let (manager, workspace) = fixture().await;
    manager
        .write_local_config(
            workspace.repository_id(),
            Some("[cleanup.done]\nenabled = false\n".into()),
        )
        .await
        .unwrap();
    let resources = (manager.spaces.claims)
        .space_resources([&workspace.id], ClaimMode::Exclusive)
        .await
        .unwrap();
    manager
        .spaces
        .mark_space_done(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            Done::default(),
            &Attacher::User,
        )
        .await
        .unwrap();
    manager
        .write_local_config(
            workspace.repository_id(),
            Some("hooks.post_done = '/usr/bin/true'\n[cleanup.done]\nenabled = false\n".into()),
        )
        .await
        .unwrap();
    manager
        .spaces
        .mark_space_done(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            Done {
                cleanup: true,
                ..Done::default()
            },
            &Attacher::User,
        )
        .await
        .unwrap_err();
    assert!(
        !manager
            .spaces
            .completion(&workspace.id)
            .await
            .unwrap()
            .unwrap()
            .cleanup
    );
    resources.release().await.unwrap();
    assert!(
        manager
            .spaces
            .mark_space_done(
                &*manager,
                &SpaceSelector::id(&workspace.id),
                Done {
                    cleanup: true,
                    ..Done::default()
                },
                &Attacher::User
            )
            .await
            .unwrap()
            .cleanup
    );
}

#[tokio::test]
async fn a_failed_hook_fails_done_and_each_repeat_runs_it_again() {
    let (manager, workspace) = fixture().await;
    let root = &manager.root;
    let runs = root.path().join("runs");
    let hook = root.path().join("post-done");
    install_hook_script(
        &hook,
        &format!("printf x >> '{}'\nexit 1\n", runs.display()),
    );
    manager
        .write_local_config(
            workspace.repository_id(),
            Some(format!(
                "hooks.post_done = '{}'\n[cleanup.done]\nenabled = false\n",
                hook.display()
            )),
        )
        .await
        .unwrap();
    let selector = SpaceSelector::id(&workspace.id);
    for _ in 0..2 {
        let done = (manager.spaces)
            .mark_space_done(&*manager, &selector, Done::default(), &Attacher::User)
            .await;
        let error = format!("{:#}", done.unwrap_err());
        assert!(error.contains("hooks.post_done"), "{error}");
        let recorded = manager.spaces.completion(&workspace.id).await.unwrap();
        assert!(recorded.is_some(), "{error}");
    }
    assert_eq!(fs::read_to_string(&runs).unwrap(), "xx");
}

#[test]
fn a_notice_names_the_first_results_and_counts_the_rest() {
    let results: Vec<_> = ["report.md", "repro.sh", "trace.log", "a.png", "b.png"]
        .into_iter()
        .zip(1..)
        .map(|(name, id)| HandedBack {
            id,
            name: name.into(),
        })
        .collect();
    assert_eq!(
        results_preview(&results),
        "report.md, repro.sh, trace.log and 2 more"
    );
    assert_eq!(results_preview(&results[..2]), "report.md, repro.sh");
}

#[test]
fn a_notice_selects_the_space_whose_results_it_names_by_number() {
    let completion = Completion {
        head: "head".into(),
        cleanup: false,
        integrated: false,
        results: vec![HandedBack {
            id: 1,
            name: "report.md".into(),
        }],
        summary: None,
        error: None,
    };
    let notice = done_notice("7", &completion, &[]);
    assert!(
        notice.contains("results in shoal files 7: report.md"),
        "{notice}"
    );
}

#[test]
fn a_completion_recorded_without_a_summary_reads() {
    let completion: Completion =
        serde_json::from_str(r#"{"head":"abc","cleanup":true,"integrated":false,"error":null}"#)
            .unwrap();
    assert_eq!(completion.summary, None);
}

async fn chat_in_repository(manager: &Fixture) -> crate::model::Space {
    let repo = manager.repository("repo").await;
    manager
        .write_local_config(&repo.id, Some("[cleanup.done]\nenabled = false\n".into()))
        .await
        .unwrap();
    manager.chat("audit", "chat", Some(&repo), None).await
}

fn summarized(summary: &str) -> Done {
    Done {
        summary: Some(summary.into()),
        ..Done::default()
    }
}

#[tokio::test]
async fn a_summary_ends_the_notice_and_each_done_replaces_it() {
    let (manager, workspace) = fixture().await;
    manager
        .write_local_config(
            workspace.repository_id(),
            Some("[cleanup.done]\nenabled = false\n".into()),
        )
        .await
        .unwrap();
    let selector = SpaceSelector::id(&workspace.id);
    let summarized = |summary: &str| Done {
        summary: Some(summary.into()),
        ..Done::default()
    };
    let completion = manager
        .spaces
        .mark_space_done(
            &*manager,
            &selector,
            summarized("No leak; the cache is freed"),
            &Attacher::User,
        )
        .await
        .unwrap();
    assert_eq!(
        completion.summary.as_deref(),
        Some("No leak; the cache is freed")
    );
    let notices = manager.done_notices().await;
    assert!(notices[0].ends_with("; summary: No leak; the cache is freed"));

    let same = summarized("No leak; the cache is freed");
    manager
        .spaces
        .mark_space_done(&*manager, &selector, same, &Attacher::User)
        .await
        .unwrap_err();
    manager
        .spaces
        .mark_space_done(
            &*manager,
            &selector,
            summarized("A leak in the cache"),
            &Attacher::User,
        )
        .await
        .unwrap();
    let notices = manager.done_notices().await;
    assert_eq!(notices.len(), 2);
    assert!(notices[1].ends_with("; summary: A leak in the cache"));

    manager
        .spaces
        .mark_space_done(&*manager, &selector, Done::default(), &Attacher::User)
        .await
        .unwrap();
    let recorded = manager
        .spaces
        .completion(&workspace.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(recorded.summary, None);
    let notices = manager.done_notices().await;
    assert!(!notices[2].contains("summary"), "{}", notices[2]);

    manager
        .spaces
        .mark_space_done(&*manager, &selector, summarized("Fixed"), &Attacher::User)
        .await
        .unwrap();
    assert_eq!(
        manager
            .spaces
            .undo_space_done(&*manager, &selector)
            .await
            .unwrap()
            .summary
            .as_deref(),
        Some("Fixed")
    );
    assert!(
        manager
            .spaces
            .completion(&workspace.id)
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn an_invalid_summary_is_refused_before_anything_is_recorded() {
    let (manager, workspace) = fixture().await;
    let report = workspace.path.join("report.md");
    fs::write(&report, "findings").unwrap();
    for summary in [
        "two\nlines".to_owned(),
        "x".repeat(crate::validate::MAX_MESSAGE_LEN + 1),
    ] {
        let done = Done {
            summary: Some(summary),
            results: vec![report.clone().into()],
            ..Done::default()
        };
        manager
            .spaces
            .mark_space_done(
                &*manager,
                &SpaceSelector::id(&workspace.id),
                done,
                &Attacher::User,
            )
            .await
            .unwrap_err();
    }
    assert!(
        manager
            .spaces
            .completion(&workspace.id)
            .await
            .unwrap()
            .is_none()
    );
    assert!(manager.done_notices().await.is_empty());
    let files = manager
        .spaces
        .attached_files(&SpaceSelector::id(&workspace.id))
        .await
        .unwrap();
    assert!(files.is_empty());
}

#[tokio::test]
async fn a_chats_summary_ends_its_notice_and_each_done_replaces_it() {
    let manager = Fixture::new().await;
    let chat = chat_in_repository(&manager).await;
    let completion = (manager.spaces.mark_space_done(
        &*manager,
        &SpaceSelector::id(&chat.id),
        summarized("No leak"),
        &Attacher::User,
    ))
    .await
    .unwrap();
    assert_eq!(completion.summary.as_deref(), Some("No leak"));
    assert!(manager.done_notices().await[0].ends_with("; summary: No leak"));
    let recorded = manager.spaces.find_space(&chat.id).await.unwrap().unwrap();
    assert!(recorded.worktree().is_none());
    assert_eq!(recorded.completion, Some(completion));

    (manager.spaces.mark_space_done(
        &*manager,
        &SpaceSelector::id(&chat.id),
        summarized("No leak"),
        &Attacher::User,
    ))
    .await
    .unwrap_err();
    (manager.spaces.mark_space_done(
        &*manager,
        &SpaceSelector::id(&chat.id),
        summarized("A leak"),
        &Attacher::User,
    ))
    .await
    .unwrap();
    let notices = manager.done_notices().await;
    assert_eq!(notices.len(), 2);
    assert!(notices[1].ends_with("; summary: A leak"));

    (manager.spaces.mark_space_done(
        &*manager,
        &SpaceSelector::id(&chat.id),
        Done::default(),
        &Attacher::User,
    ))
    .await
    .unwrap();
    let recorded = manager.spaces.find_space(&chat.id).await.unwrap().unwrap();
    assert!(recorded.worktree().is_none());
    assert_eq!(recorded.completion.unwrap().summary, None);

    (manager.spaces.mark_space_done(
        &*manager,
        &SpaceSelector::id(&chat.id),
        summarized("Fixed"),
        &Attacher::User,
    ))
    .await
    .unwrap();
    let withdrawn = manager
        .spaces
        .undo_space_done(&*manager, &SpaceSelector::id(&chat.id))
        .await
        .unwrap();
    assert_eq!(withdrawn.summary.as_deref(), Some("Fixed"));
    let recorded = manager.spaces.find_space(&chat.id).await.unwrap().unwrap();
    assert!(recorded.worktree().is_none());
    assert_eq!(recorded.completion, None);
}

#[tokio::test]
async fn an_invalid_chat_summary_is_refused_before_anything_is_recorded() {
    let manager = Fixture::new().await;
    let root = &manager.root;
    let chat = chat_in_repository(&manager).await;
    let report = root.path().join("report.md");
    std::fs::write(&report, "findings").unwrap();
    for summary in [
        "two\nlines".to_owned(),
        "x".repeat(crate::validate::MAX_MESSAGE_LEN + 1),
    ] {
        let done = Done {
            results: vec![report.clone().into()],
            ..summarized(&summary)
        };
        (manager.spaces.mark_space_done(
            &*manager,
            &SpaceSelector::id(&chat.id),
            done,
            &Attacher::User,
        ))
        .await
        .unwrap_err();
    }
    let recorded = manager.spaces.find_space(&chat.id).await.unwrap().unwrap();
    assert!(recorded.worktree().is_none());
    assert_eq!(recorded.completion, None);
    assert!(manager.done_notices().await.is_empty());
    let files = manager
        .spaces
        .attached_files(&SpaceSelector::id(&chat.id))
        .await;
    assert!(files.unwrap().is_empty());
}

#[tokio::test]
async fn a_chats_post_done_hook_runs_where_it_works() {
    let manager = Fixture::new().await;
    let root = &manager.root;
    let chat = chat_in_repository(&manager).await;
    let ran_in = root.path().join("ran-in");
    let hook = root.path().join("post-done");
    install_hook_script(&hook, &format!("pwd -P > '{}'\n", ran_in.display()));
    let config = format!(
        "hooks.post_done = '{}'\n[cleanup.done]\nenabled = false\n",
        hook.display()
    );
    let repository = chat.repository_id().cloned().unwrap();
    (manager.write_local_config(&repository, Some(config)))
        .await
        .unwrap();
    let selector = SpaceSelector::id(&chat.id);
    (manager
        .spaces
        .mark_space_done(&*manager, &selector, Done::default(), &Attacher::User))
    .await
    .unwrap();
    let workdir = fs::canonicalize(chat.workdir.path()).unwrap();
    assert_eq!(
        fs::read_to_string(&ran_in).unwrap().trim_end(),
        workdir.to_str().unwrap()
    );
}

#[tokio::test]
async fn done_whose_demos_do_not_stop_fails_but_stays_recorded() {
    let manager = Fixture::supplying(crate::stand_in::CONFIG, |daemon| {
        daemon.alone();
        daemon.demos = Box::new(crate::stand_in::demos::Stuck);
    })
    .await;
    let repo = manager.repository("repo").await;
    let disabled = "[cleanup.done]\nenabled = false\n";
    (manager.write_local_config(&repo.id, Some(disabled.into())))
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "finished".into(), None, None, None)
        .await
        .unwrap();
    let selector = SpaceSelector::id(&workspace.id);

    let done =
        (manager.spaces).mark_space_done(&*manager, &selector, Done::default(), &Attacher::User);
    let error = format!("{:#}", done.await.unwrap_err());

    assert!(error.contains("shoal demo stop"), "{error}");
    let recorded = manager.spaces.completion(&workspace.id).await.unwrap();
    assert!(recorded.is_some(), "{error}");
}

#[tokio::test]
async fn an_unsettled_pooled_space_cannot_be_marked_done() {
    let manager = Fixture::supplying(crate::stand_in::CONFIG, |supplied| {
        supplied.alone();
        supplied.pool_records = Box::new(crate::stand_in::pool_records::Unsettled);
    })
    .await;
    let chat = manager.chat("pooled", "chat", None, None).await;
    let selector = SpaceSelector::id(&chat.id);
    let done = (manager.spaces)
        .mark_space_done(&*manager, &selector, Done::default(), &Attacher::User)
        .await;
    let error = format!("{:#}", done.unwrap_err());
    assert!(error.contains("recorded again"), "{error}");
    assert_eq!(manager.spaces.completion(&chat.id).await.unwrap(), None);
}

#[tokio::test]
async fn completion_refuses_a_workspace_that_failed_after_dispatch() {
    use shoal_protocol::{state::WorkspaceState, target_checks::TargetCheck};
    let (manager, workspace) = fixture().await;
    let space = Space::from(workspace);
    let event = TargetCheck::Completion(CompletionEvent::Mark { cleanup: false });
    event.judge(&space).require().unwrap();
    manager
        .spaces
        .set_state(&space.id, WorkspaceState::Failed, None)
        .await
        .unwrap();
    let result = manager
        .spaces
        .persist_completion(
            &space,
            &shoal_protocol::test_support::completion(),
            Request {
                keep_demos: false,
                runs_hook: false,
            },
            manager.spaces.alerting(&*manager).await,
        )
        .await;
    let error = result.expect_err("stale completion succeeded").to_string();
    assert!(error.contains("shoal setup"), "{error}");
    assert!(
        manager
            .spaces
            .completion(&space.id)
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn a_completion_wakes_its_spaces_watch() {
    let manager = Fixture::new().await;
    let mut watch = manager.store.watch_records([done_interest()]);
    let id = SpaceId::from("finished");
    (manager.store)
        .write(move |tx| {
            shoal_store::test_support::seeds::bare_space(tx, &id)?;
            record_done(tx, &id)
        })
        .await
        .unwrap();
    let space = (SpaceKind::NAME, shoal_store::Key::new("finished"));
    let changes = shoal_store::watches::Changes::Keys([space].into());
    assert_eq!(watch.drain(), Some(changes));
}

const MARKS: Request = Request {
    keep_demos: false,
    runs_hook: false,
};

#[tokio::test]
async fn a_mark_commits_its_notice_and_the_agents_end_before_any_dispatch() {
    let (manager, workspace) = fixture().await;
    let space = Space::from(workspace);
    let completion = shoal_protocol::test_support::completion();

    let follow_ups = (manager.spaces)
        .persist_completion(
            &space,
            &completion,
            MARKS,
            manager.spaces.alerting(&*manager).await,
        )
        .await
        .unwrap();

    let recorded = manager.spaces.completion(&space.id).await.unwrap();
    assert_eq!(recorded, Some(completion));
    let notices = manager.done_notices().await;
    assert_eq!(notices.len(), 1, "{notices:?}");
    let finished = FinishedAgents(space.id.clone());
    let finished = FollowUp::Agents(ForeignFollowUps::new(finished));
    assert!(follow_ups.calls().contains(&finished), "{follow_ups:#?}");
}

#[tokio::test]
async fn a_refused_notice_rolls_the_completion_back() {
    let (manager, workspace) = fixture().await;
    let selector = SpaceSelector::id(&workspace.id);
    let refusal = Refusal::of(&["alerts"], "disk full").only(Changes::Puts);
    refusal.impose_in(&manager.store).await.unwrap();

    let done = (manager.spaces)
        .mark_space_done(&*manager, &selector, Done::default(), &Attacher::User)
        .await;

    refusals::lift_in(&manager.store).await.unwrap();
    let error = format!("{:#}", done.unwrap_err());
    assert!(error.contains("disk full"), "{error}");
    assert_eq!(
        manager.spaces.completion(&workspace.id).await.unwrap(),
        None
    );
    assert_eq!(manager.done_notices().await, Vec::<String>::new());
}

/// An admission that holds the queue gate, as one that starts a restore
/// does, finishes before the completion cancels the space's restores.
#[tokio::test]
async fn a_mark_waits_for_an_admission_under_way() {
    let (manager, workspace) = fixture().await;
    let selector = SpaceSelector::id(&workspace.id);
    let admission = Wanted::sole(ClaimKind::QueueAdmission);
    let gate = manager.spaces.claims.take(admission).await.unwrap();

    let done =
        (manager.spaces).mark_space_done(&*manager, &selector, Done::default(), &Attacher::User);
    tokio::pin!(done);
    tokio::select! {
        marked = &mut done => panic!("marked done during an admission: {marked:?}"),
        _ = manager.spaces.claims.refused.notified() => {}
    }
    assert_eq!(
        manager.spaces.completion(&workspace.id).await.unwrap(),
        None
    );
    gate.release().await.unwrap();

    done.await.unwrap();
    assert!(
        manager
            .spaces
            .completion(&workspace.id)
            .await
            .unwrap()
            .is_some()
    );
}

async fn reopen(manager: &Fixture, space: &Space) -> Result<FollowUps> {
    let (records, space) = (manager.spaces.records.clone(), space.clone());
    (manager.store)
        .write(move |tx| reopen_for_resume(tx, &*records, &space))
        .await
}

#[tokio::test]
async fn a_resume_withdraws_the_completion_in_its_write() {
    let (manager, workspace) = fixture().await;
    let selector = SpaceSelector::id(&workspace.id);
    (manager.spaces)
        .mark_space_done(&*manager, &selector, Done::default(), &Attacher::User)
        .await
        .unwrap();

    let follow_ups = reopen(&manager, &Space::from(workspace.clone()))
        .await
        .unwrap();

    assert_eq!(
        manager.spaces.completion(&workspace.id).await.unwrap(),
        None
    );
    assert_ne!(follow_ups, FollowUps::default());
}

#[tokio::test]
async fn a_resume_of_open_work_changes_nothing() {
    let (manager, workspace) = fixture().await;

    let follow_ups = reopen(&manager, &Space::from(workspace)).await.unwrap();

    assert_eq!(follow_ups, FollowUps::default());
}

/// Work under way, such as a PR marked ready, holds the space's item claim,
/// which a resume of unfinished work does not wait for.
#[tokio::test]
async fn preparing_a_resume_of_open_work_takes_no_item_claim() {
    let (manager, workspace) = fixture().await;
    let held = (manager.spaces.claims.space_items([&workspace.id]))
        .await
        .unwrap();

    let prepared = manager.spaces.prepare_reopen(&*manager, &workspace.id);
    let (claim, space) = tokio::select! {
        prepared = prepared => prepared.unwrap(),
        _ = manager.spaces.claims.refused.notified() => panic!("waited for the item claim"),
    };

    assert!(claim.is_none());
    assert_eq!(space.map(|space| space.id), Some(workspace.id.clone()));
    held.release().await.unwrap();
}

/// The state that refuses `shoal done --undo` keeps the completion, and the
/// agent resumes all the same.
#[tokio::test]
async fn a_resume_of_a_failed_workspace_keeps_its_completion() {
    use shoal_protocol::state::WorkspaceState;
    let (manager, workspace) = fixture().await;
    let id = workspace.id.clone();
    (manager.store)
        .write(move |tx| record_done(tx, &id))
        .await
        .unwrap();
    (manager.spaces)
        .set_state(&workspace.id, WorkspaceState::Failed, None)
        .await
        .unwrap();

    let follow_ups = reopen(&manager, &Space::from(workspace.clone()))
        .await
        .unwrap();

    assert_eq!(follow_ups, FollowUps::default());
    assert!(
        manager
            .spaces
            .completion(&workspace.id)
            .await
            .unwrap()
            .is_some()
    );
}
