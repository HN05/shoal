use shoal_protocol::{
    item_numbers::ItemNumber,
    launches::settling::ModeOption,
    removal::UnsavedWork,
    subscriptions::{
        Update,
        records::{Record, Topic},
    },
};

use super::{Config, Model, Selection};
use crate::{
    Msg,
    effects::{DaemonEffect, Effect, ShellEffect, TerminalTarget},
    fixtures::{
        NOW, REPOSITORY, SESSION_FILE, approval, at, changed, chat, followed_session, message,
        model_with, post, removal, replied, session_end, session_events, session_page, space,
        start_choices, thread, workspace,
    },
    messages::PanelTab,
    replica::Source,
    settings::{Change, Theme},
    starts::{StartItem, StartOf, TitledItem},
    views::Kept,
    writes::{Accepted, ShownRequest, Start, Write},
};

fn daemon(effects: &[Effect]) -> Vec<DaemonEffect> {
    (effects.iter())
        .filter_map(|effect| match effect {
            Effect::Daemon(effect) => Some(effect.clone()),
            Effect::Shell(_) => None,
        })
        .collect()
}

fn written(effects: &[Effect]) -> Vec<Write> {
    (daemon(effects).into_iter())
        .filter_map(|effect| match effect {
            DaemonEffect::Write { write, .. } => Some(write),
            _ => None,
        })
        .collect()
}

fn notices(model: &Model) -> Vec<(String, String)> {
    (model.ui.notices.iter())
        .map(|notice| (notice.title.clone(), notice.detail.clone()))
        .collect()
}

#[test]
fn a_new_model_subscribes_to_every_topic() {
    let (_, effects) = Model::new(Config::default(), at(NOW), None);
    assert_eq!(
        daemon(&effects),
        [DaemonEffect::Subscribe {
            topics: Topic::ALL.to_vec()
        }]
    );
}

#[test]
fn a_message_shows_pending_until_the_daemon_accepts_it() {
    let target = workspace("w1", 1, "fix", 0);
    let mut model = model_with(vec![space(target.clone())]);
    model.update(Msg::SelectSpace(target.space.id.clone()));
    model.update(Msg::EditComposer("  hello  ".to_owned()));
    let effects = model.update(Msg::SubmitComposer);
    let expected = Write::Message {
        space: target.space.id.clone(),
        text: "hello".to_owned(),
    };
    assert_eq!(written(&effects), [expected]);
    assert!(!model.ui.composers.contains_key(&target.space.id));
    model.update(changed(Record::Alert(message(1, &target, "hello", NOW))));
    assert_eq!(model.writes.pending().count(), 1);
    let id = model.writes.pending().next().unwrap().id;
    let accepted = Accepted::default();
    model.update(Msg::WriteAccepted { id, accepted });
    assert_eq!(model.writes.pending().count(), 0);
}

#[test]
fn an_empty_composer_sends_nothing() {
    let target = workspace("w1", 1, "fix", 0);
    let mut model = model_with(vec![space(target.clone())]);
    model.update(Msg::SelectSpace(target.space.id.clone()));
    model.update(Msg::EditComposer("   ".to_owned()));
    assert!(model.update(Msg::SubmitComposer).is_empty());
}

#[test]
fn a_refused_message_rolls_back_into_the_composer_with_the_reason() {
    let target = workspace("w1", 1, "fix", 0);
    let mut model = model_with(vec![space(target.clone())]);
    model.update(Msg::SelectSpace(target.space.id.clone()));
    model.update(Msg::EditComposer("hello".to_owned()));
    model.update(Msg::SubmitComposer);
    let id = model.writes.pending().next().unwrap().id;
    model.update(Msg::WriteRefused {
        id,
        reason: "the space is gone".to_owned(),
    });
    assert_eq!(model.writes.pending().count(), 0);
    assert_eq!(model.ui.composers[&target.space.id], "hello");
    assert_eq!(
        notices(&model),
        [(
            "Message not sent".to_owned(),
            "the space is gone".to_owned()
        )]
    );
}

#[test]
fn a_refused_message_returns_before_what_the_user_typed_since() {
    let target = workspace("w1", 1, "fix", 0);
    let mut model = model_with(vec![space(target.clone())]);
    model.update(Msg::SelectSpace(target.space.id.clone()));
    model.update(Msg::EditComposer("hello".to_owned()));
    model.update(Msg::SubmitComposer);
    model.update(Msg::EditComposer("newer".to_owned()));
    let id = model.writes.pending().next().unwrap().id;
    let reason = "refused".to_owned();
    model.update(Msg::WriteRefused { id, reason });
    assert_eq!(model.ui.composers[&target.space.id], "hello\n\nnewer");
}

#[test]
fn a_draft_starts_once_it_has_a_task_with_a_branch_only_when_named() {
    let mut model = model_with(Vec::new());
    model.update(Msg::NewThread(REPOSITORY.into()));
    model.update(Msg::EditBranch("  ".to_owned()));
    assert!(model.update(Msg::SubmitComposer).is_empty());
    model.update(Msg::EditComposer("Fix the login".to_owned()));
    let effects = model.update(Msg::SubmitComposer);
    let Write::Start(start) = &written(&effects)[0] else {
        panic!("expected a start: {effects:?}");
    };
    assert_eq!(start.branch, None);
    assert!(matches!(model.ui.selection, Selection::Starting(_)));
}

#[test]
fn an_agent_takes_one_interrupt_or_resume_until_the_daemon_answers() {
    let mut target = workspace("w1", 1, "fix", 0);
    target.space.space_state.agent = shoal_protocol::space_state::AgentStage::Running {
        turn: Some(shoal_protocol::state::AgentState::Working),
    };
    let space_id = target.space.id.clone();
    let mut model = model_with(vec![space(target)]);
    model.update(Msg::SelectSpace(space_id.clone()));
    let interrupts = |model: &Model| {
        let crate::views::Main::Thread(view) = model.screen().main else {
            panic!("expected a thread");
        };
        (view.header.actions.iter()).any(|action| matches!(action.msg, Msg::Interrupt(_)))
    };
    assert!(interrupts(&model));

    let effects = model.update(Msg::Interrupt(space_id.clone()));

    let interrupt = Write::Interrupt {
        space: space_id.clone(),
    };
    assert_eq!(written(&effects), [interrupt]);
    assert!(!interrupts(&model), "an interrupt is on its way");
    assert!(model.update(Msg::Interrupt(space_id.clone())).is_empty());
    assert!(model.update(Msg::Resume(space_id.clone())).is_empty());
    let id = model.writes.pending().next().unwrap().id;
    let accepted = Accepted::default();
    model.update(Msg::WriteAccepted { id, accepted });
    assert_eq!(model.writes.pending().count(), 0);
    assert!(
        interrupts(&model),
        "the agent works until an update says otherwise"
    );

    model.update(Msg::Interrupt(space_id));
    let id = model.writes.pending().next().unwrap().id;
    let reason = "claude takes no interrupt".to_owned();
    model.update(Msg::WriteRefused { id, reason });
    let refused = (
        "Turn not interrupted".to_owned(),
        "claude takes no interrupt".to_owned(),
    );
    assert_eq!(notices(&model), [refused]);
}

#[test]
fn a_resume_names_the_commands_it_left_stopped() {
    let mut target = workspace("w1", 1, "fix", 0);
    target.space.space_state.agent =
        shoal_protocol::space_state::AgentStage::Stopped { cause: None };
    let space_id = target.space.id.clone();
    let mut model = model_with(vec![space(target)]);
    model.update(Msg::Resume(space_id));
    let id = model.writes.pending().next().unwrap().id;
    let argv = |words: &[&str]| words.iter().map(|word| (*word).to_owned()).collect();
    let accepted = Accepted {
        stopped_commands: vec![
            argv(&["cargo", "test"]),
            argv(&["rm", "-rf", "build cache", "$HOME;x"]),
        ],
        ..Accepted::default()
    };

    model.update(Msg::WriteAccepted { id, accepted });

    let [notice] = &model.screen().notices[..] else {
        panic!("expected one notice: {:?}", notices(&model));
    };
    assert_eq!(notice.title, "Commands not restarted");
    let reruns = "shoal run --workspace s1 -- cargo test\n\
                  shoal run --workspace s1 -- rm -rf 'build cache' '$HOME;x'";
    assert_eq!(notice.kept, Some(Kept::Commands(reruns.to_owned())));
}

#[test]
fn a_space_is_removed_only_once_the_user_confirms_what_its_check_showed() {
    let target = workspace("w1", 1, "fix", 0);
    let space_id = target.space.id.clone();
    let mut model = model_with(vec![space(target)]);
    model.update(Msg::SelectSpace(space_id.clone()));

    let effects = model.update(Msg::RemoveSpace(space_id.clone()));

    let check = DaemonEffect::CheckRemoval {
        space: space_id.clone(),
    };
    assert_eq!(daemon(&effects), [check]);
    let asked = model.screen().removal.expect("a removal to confirm");
    assert_eq!(asked.title, "Remove #1 fix?");
    assert!(asked.confirm.is_none(), "the check has yet to answer");
    assert!(model.update(Msg::ConfirmRemoval).is_empty());

    model.update(Msg::RemovalChecked {
        space: space_id.clone(),
        result: Ok(Box::new(removal("w1"))),
    });
    let checked = model.screen().removal.expect("a removal to confirm");
    assert_eq!(checked.changed_files, ["?? notes.md"]);
    let effects = model.update(checked.confirm.expect("a checked removal").msg);

    let remove = Write::Remove {
        space: space_id.clone(),
        unsaved: UnsavedWork::All,
        pooled: false,
    };
    assert_eq!(written(&effects), [remove]);
    assert!(model.screen().removal.is_none());
    let crate::views::Main::Thread(view) = model.screen().main else {
        panic!("expected a thread");
    };
    let offered =
        (view.header.actions.iter()).any(|action| matches!(action.msg, Msg::RemoveSpace(_)));
    assert!(!offered, "a removal is on its way");
    assert!(model.update(Msg::RemoveSpace(space_id)).is_empty());

    let id = model.writes.pending().next().unwrap().id;
    let reason = "its files changed since the check".to_owned();
    model.update(Msg::WriteRefused { id, reason });
    let refused = (
        "Thread not removed".to_owned(),
        "its files changed since the check".to_owned(),
    );
    assert_eq!(notices(&model), [refused]);
}

#[test]
fn a_removal_the_user_left_takes_no_answer() {
    let target = workspace("w1", 1, "fix", 0);
    let space_id = target.space.id.clone();
    let mut model = model_with(vec![space(target)]);
    model.update(Msg::RemoveSpace(space_id.clone()));
    model.update(Msg::CancelRemoval);

    model.update(Msg::RemovalChecked {
        space: space_id.clone(),
        result: Ok(Box::new(removal("w1"))),
    });

    assert!(model.screen().removal.is_none());

    model.update(Msg::RemoveSpace(space_id.clone()));
    model.update(Msg::RemovalChecked {
        space: space_id,
        result: Err("workspace is preparing; wait for that operation to finish".to_owned()),
    });

    assert!(model.screen().removal.is_none());
    assert_eq!(notices(&model)[0].0, "Thread not removed");
}

#[test]
fn a_draft_reads_what_its_repository_offers_each_time_it_opens() {
    let mut model = model_with(Vec::new());
    let repository: shoal_ids::repository_ids::RepositoryId = REPOSITORY.into();
    let read = DaemonEffect::ReadStartChoices {
        of: StartOf::repository(repository.clone()),
    };
    for _ in 0..2 {
        let effects = model.update(Msg::NewThread(repository.clone()));
        assert_eq!(daemon(&effects), std::slice::from_ref(&read));
        model.update(Msg::StartChoicesLost {
            of: StartOf::repository(repository.clone()),
        });
    }
}

#[test]
fn a_draft_opened_during_a_read_of_its_repository_starts_no_other() {
    let mut model = model_with(Vec::new());
    model.update(Msg::NewThread(REPOSITORY.into()));

    let effects = model.update(Msg::NewThread(REPOSITORY.into()));

    assert!(daemon(&effects).is_empty(), "{effects:?}");
}

fn login_issue() -> TitledItem {
    TitledItem {
        item: StartItem::Issue(42),
        title: "Login fails".to_owned(),
    }
}

/// A model that drafts a thread on [`login_issue`], and what that read.
fn drafted_on_an_issue() -> (Model, Vec<Effect>) {
    let mut model = model_with(Vec::new());
    let effects = model.update(Msg::NewThreadOn {
        repository: REPOSITORY.into(),
        item: login_issue(),
    });
    (model, effects)
}

#[test]
fn a_draft_on_an_item_reads_what_the_daemon_offers_a_start_on_it() {
    let (mut model, effects) = drafted_on_an_issue();
    let on_issue = StartOf {
        repository: REPOSITORY.into(),
        item: Some(StartItem::Issue(42)),
    };
    assert_eq!(
        daemon(&effects),
        [DaemonEffect::ReadStartChoices { of: on_issue }]
    );

    let effects = model.update(Msg::DetachItem);

    let alone = StartOf::repository(REPOSITORY.into());
    assert_eq!(
        daemon(&effects),
        [DaemonEffect::ReadStartChoices { of: alone }]
    );
    assert_eq!(model.ui.drafts[REPOSITORY].item, None);
}

#[test]
fn a_draft_on_an_item_starts_without_a_task_or_a_branch() {
    let (mut model, _) = drafted_on_an_issue();
    model.update(Msg::EditBranch("fix-login".to_owned()));

    let start = started(&model.update(Msg::SubmitComposer));

    assert_eq!(start.item, Some(login_issue()));
    assert_eq!((start.task.as_str(), start.branch), ("", None));
}

#[test]
fn a_refused_start_on_an_item_returns_the_item_to_its_draft() {
    let (mut model, _) = drafted_on_an_issue();
    model.update(Msg::SubmitComposer);
    let id = model.writes.pending().next().unwrap().id;
    let reason = "another thread works issue #42".to_owned();

    model.update(Msg::WriteRefused { id, reason });

    assert_eq!(model.ui.drafts[REPOSITORY].item, Some(login_issue()));
}

#[test]
fn a_refused_start_on_an_item_stays_out_of_a_draft_begun_since() {
    let (mut model, _) = drafted_on_an_issue();
    model.update(Msg::EditComposer("Only the admin login".to_owned()));
    model.update(Msg::SubmitComposer);
    let id = model.writes.pending().next().unwrap().id;
    model.update(Msg::NewThread(REPOSITORY.into()));
    model.update(Msg::EditBranch("fix-search".to_owned()));
    model.update(Msg::EditComposer("Fix the search".to_owned()));
    let reason = "another thread works issue #42".to_owned();

    model.update(Msg::WriteRefused { id, reason });

    let draft = &model.ui.drafts[REPOSITORY];
    assert_eq!(
        (
            draft.item.as_ref(),
            draft.branch.as_str(),
            draft.task.as_str()
        ),
        (None, "fix-search", "Fix the search")
    );
    let [notice] = &model.screen().notices[..] else {
        panic!("expected one notice: {:?}", notices(&model));
    };
    assert_eq!(
        notice.detail,
        "Issue #42 Login fails: another thread works issue #42"
    );
    assert_eq!(
        notice.kept,
        Some(Kept::Unsent("Only the admin login".to_owned()))
    );
}

#[test]
fn a_refused_start_on_a_branch_stays_out_of_a_draft_on_an_item_begun_since() {
    let mut model = model_with(Vec::new());
    model.update(Msg::NewThread(REPOSITORY.into()));
    model.update(Msg::EditBranch("fix-search".to_owned()));
    model.update(Msg::EditComposer("Fix the search".to_owned()));
    model.update(Msg::SubmitComposer);
    let id = model.writes.pending().next().unwrap().id;
    model.update(Msg::NewThreadOn {
        repository: REPOSITORY.into(),
        item: login_issue(),
    });
    let reason = "no agent is configured".to_owned();

    model.update(Msg::WriteRefused { id, reason });

    let draft = &model.ui.drafts[REPOSITORY];
    assert_eq!(
        (
            draft.item.clone(),
            draft.branch.as_str(),
            draft.task.as_str()
        ),
        (Some(login_issue()), "", "")
    );
    let [notice] = &model.screen().notices[..] else {
        panic!("expected one notice: {:?}", notices(&model));
    };
    assert_eq!(notice.detail, "Branch fix-search: no agent is configured");
    assert_eq!(notice.kept, Some(Kept::Unsent("Fix the search".to_owned())));
}

#[test]
fn a_refused_start_on_an_item_returns_to_a_draft_left_blank_since() {
    let (mut model, _) = drafted_on_an_issue();
    model.update(Msg::SubmitComposer);
    let id = model.writes.pending().next().unwrap().id;
    model.update(Msg::NewThread(REPOSITORY.into()));
    let reason = "another thread works issue #42".to_owned();

    model.update(Msg::WriteRefused { id, reason });

    assert_eq!(model.ui.drafts[REPOSITORY].item, Some(login_issue()));
    assert_eq!(
        notices(&model),
        [(
            "Thread not started".to_owned(),
            "another thread works issue #42".to_owned()
        )]
    );
}

fn started(effects: &[Effect]) -> Start {
    match &written(effects)[..] {
        [Write::Start(start)] => start.clone(),
        written => panic!("expected a start: {written:?}"),
    }
}

#[test]
fn a_start_leaves_out_the_branch_of_a_mode_whose_workspace_opens_on_none() {
    let mut model = model_with(Vec::new());
    model.update(Msg::NewThread(REPOSITORY.into()));
    let mut choices = start_choices(&["claude"], None);
    choices.modes.push(ModeOption {
        name: "audit".into(),
        worktree: true,
        branch: false,
        repository: true,
    });
    model.update(Msg::StartChoicesRead {
        of: StartOf::repository(REPOSITORY.into()),
        choices,
    });
    model.update(Msg::EditBranch("fix-login".to_owned()));
    model.update(Msg::EditComposer("Audit the login".to_owned()));
    model.update(Msg::ChooseMode("audit".into()));

    let start = started(&model.update(Msg::SubmitComposer));

    let mode = start.mode.as_ref().map(ToString::to_string);
    assert_eq!((mode.as_deref(), start.branch), (Some("audit"), None));
}

#[test]
fn a_start_names_neither_once_the_daemon_cannot_read_the_choices_again() {
    let mut model = model_with(Vec::new());
    model.update(Msg::NewThread(REPOSITORY.into()));
    model.update(Msg::StartChoicesRead {
        of: StartOf::repository(REPOSITORY.into()),
        choices: start_choices(&["claude", "codex"], Some("codex")),
    });
    model.update(Msg::EditComposer("Fix the login".to_owned()));
    model.update(Msg::NewThread(REPOSITORY.into()));
    model.update(Msg::StartChoicesLost {
        of: StartOf::repository(REPOSITORY.into()),
    });

    let start = started(&model.update(Msg::SubmitComposer));

    assert_eq!((start.mode, start.agent), (None, None));
}

#[test]
fn a_start_names_the_mode_and_agent_its_draft_settled_on() {
    let mut model = model_with(Vec::new());
    model.update(Msg::NewThread(REPOSITORY.into()));
    model.update(Msg::StartChoicesRead {
        of: StartOf::repository(REPOSITORY.into()),
        choices: start_choices(&["claude", "codex"], None),
    });
    model.update(Msg::EditBranch("fix-login".to_owned()));
    model.update(Msg::EditComposer("Plan the login fix".to_owned()));
    model.update(Msg::ChooseMode("plan".into()));
    model.update(Msg::ChooseAgent("codex".parse().unwrap()));

    let effects = model.update(Msg::SubmitComposer);

    let Write::Start(start) = &written(&effects)[0] else {
        panic!("expected a start: {effects:?}");
    };
    let named = (
        start.mode.as_ref().map(ToString::to_string),
        start.agent.as_ref().map(ToString::to_string),
    );
    assert_eq!(named, (Some("plan".to_owned()), Some("codex".to_owned())));
    assert_eq!(start.branch, None, "plan starts no workspace");
    let id = model.writes.pending().next().unwrap().id;
    let reason = "codex is not installed".to_owned();
    model.update(Msg::WriteRefused { id, reason });
    let draft = &model.ui.drafts[REPOSITORY];
    assert_eq!(
        draft.mode.as_ref().map(ToString::to_string).as_deref(),
        Some("plan")
    );
    assert_eq!(
        draft.agent.as_ref().map(ToString::to_string).as_deref(),
        Some("codex")
    );
}

#[test]
fn an_accepted_start_selects_the_space_it_created() {
    let mut model = model_with(Vec::new());
    model.update(Msg::NewThread(REPOSITORY.into()));
    model.update(Msg::EditBranch("fix-login".to_owned()));
    model.update(Msg::EditComposer("Fix the login".to_owned()));
    let effects = model.update(Msg::SubmitComposer);
    let Some(DaemonEffect::Write { id, .. }) = daemon(&effects).into_iter().next() else {
        panic!("expected a write: {effects:?}");
    };
    let accepted = Accepted {
        created: Some("w9".into()),
        ..Accepted::default()
    };
    model.update(Msg::WriteAccepted { id, accepted });
    assert_eq!(model.ui.selection, Selection::Space("w9".into()));
    model.update(changed(space(workspace("w9", 9, "fix-login", NOW))));
    assert_eq!(model.writes.pending().count(), 0);
}

#[test]
fn a_refused_start_returns_to_its_draft() {
    let mut model = model_with(Vec::new());
    model.update(Msg::NewThread(REPOSITORY.into()));
    model.update(Msg::EditBranch("fix-login".to_owned()));
    model.update(Msg::EditComposer("Fix the login".to_owned()));
    model.update(Msg::SubmitComposer);
    let id = model.writes.pending().next().unwrap().id;
    let reason = "no agent is configured".to_owned();
    model.update(Msg::WriteRefused { id, reason });
    assert_eq!(model.ui.selection, Selection::Draft(REPOSITORY.into()));
    let draft = &model.ui.drafts[REPOSITORY];
    assert_eq!(
        (draft.branch.as_str(), draft.task.as_str()),
        ("fix-login", "Fix the login")
    );
}

#[test]
fn a_refused_start_returns_the_branch_its_mode_left_out() {
    let mut model = model_with(Vec::new());
    model.update(Msg::NewThread(REPOSITORY.into()));
    model.update(Msg::StartChoicesRead {
        of: StartOf::repository(REPOSITORY.into()),
        choices: start_choices(&["claude"], None),
    });
    model.update(Msg::EditBranch("fix-login".to_owned()));
    model.update(Msg::EditComposer("Plan the login fix".to_owned()));
    model.update(Msg::ChooseMode("plan".into()));
    let start = started(&model.update(Msg::SubmitComposer));
    assert_eq!(start.branch, None);
    let id = model.writes.pending().next().unwrap().id;
    let reason = "no agent is configured".to_owned();

    model.update(Msg::WriteRefused { id, reason });

    assert_eq!(model.ui.drafts[REPOSITORY].branch, "fix-login");
}

#[test]
fn a_start_refused_after_the_user_moved_on_waits_in_its_draft() {
    let target = workspace("w1", 1, "fix", 0);
    let mut model = model_with(vec![space(target.clone())]);
    model.update(Msg::NewThread(REPOSITORY.into()));
    model.update(Msg::EditComposer("Fix the login".to_owned()));
    model.update(Msg::SubmitComposer);
    model.update(Msg::SelectSpace(target.space.id.clone()));
    let id = model.writes.pending().next().unwrap().id;
    let reason = "no agent is configured".to_owned();
    model.update(Msg::WriteRefused { id, reason });
    assert_eq!(
        model.ui.selection,
        Selection::Space(target.space.id.clone())
    );
    model.update(Msg::NewThread(REPOSITORY.into()));
    assert_eq!(model.ui.drafts[REPOSITORY].task, "Fix the login");
}

#[test]
fn a_second_decision_on_the_same_request_waits_for_the_first() {
    let mut model = model_with(Vec::new());
    let request = ShownRequest::new(approval("w1", 1, 2));
    let first = model.update(Msg::Decide {
        request: request.clone(),
        approve: true,
    });
    let second = model.update(Msg::Decide {
        request,
        approve: false,
    });
    assert_eq!(written(&first).len(), 1);
    assert!(second.is_empty());
}

#[test]
fn an_invalid_name_is_refused_without_a_write() {
    let mut model = model_with(Vec::new());
    let effects = model.update(Msg::Rename {
        space: "w1".into(),
        name: "  ".to_owned(),
    });
    assert!(effects.is_empty());
    assert_eq!(notices(&model)[0].0, "Rename refused");
}

#[test]
fn a_client_that_stores_its_replica_stores_each_batch() {
    let config = Config {
        stores_replica: true,
        ..Config::default()
    };
    let (mut model, _) = Model::new(config, at(NOW), None);
    let effects = model.update(changed(space(workspace("w1", 1, "fix", 0))));
    assert!(
        matches!(effects.as_slice(), [Effect::Shell(ShellEffect::Store(_))]),
        "{effects:?}"
    );
    assert!(
        model_with(Vec::new())
            .update(changed(space(workspace("w1", 1, "fix", 0))))
            .is_empty()
    );
}

#[test]
fn losing_a_source_tells_the_user_once() {
    let mut model = model_with(Vec::new());
    for _ in 0..2 {
        model.update(Msg::SourceLost {
            source: Source::local(),
            reason: "the daemon stopped".to_owned(),
        });
    }
    assert_eq!(
        notices(&model),
        [(
            "Connection lost".to_owned(),
            "the daemon stopped".to_owned()
        )]
    );
}

#[test]
fn the_right_panel_reads_what_its_tab_shows_of_the_selected_space() {
    let work = workspace("w1", 1, "fix", 0);
    let talk = chat("c1", 2, 0);
    let mut model = model_with(vec![space(work.clone()), space(talk.clone())]);
    model.update(Msg::SelectSpace(work.space.id.clone()));
    let effects = daemon(&model.update(Msg::OpenPanel(PanelTab::Diff)));
    assert!(
        matches!(&effects[..], [DaemonEffect::LoadDiff { space, .. }] if *space == work.space.id),
        "{effects:?}"
    );
    let effects = daemon(&model.update(Msg::OpenPanel(PanelTab::Files)));
    assert!(
        matches!(&effects[..], [DaemonEffect::LoadFiles { space, .. }] if *space == work.space.id),
        "{effects:?}"
    );
    assert!(model.update(Msg::OpenPanel(PanelTab::Pr)).is_empty());
    model.update(Msg::OpenPanel(PanelTab::Diff));
    let effects = daemon(&model.update(Msg::SelectSpace(talk.space.id.clone())));
    let reads = |effect: &DaemonEffect| matches!(effect, DaemonEffect::LoadDiff { .. });
    assert!(!effects.iter().any(reads), "{effects:?}");
}

#[test]
fn opening_the_drawer_shows_the_agents_terminal() {
    let work = workspace("w1", 1, "fix", 0);
    let mut model = model_with(vec![space(work.clone())]);
    model.update(Msg::SelectSpace(work.space.id.clone()));
    let effects = model.update(Msg::ToggleDrawer);
    let agent = TerminalTarget::Agent {
        space: work.space.id.clone(),
    };
    assert!(
        matches!(&effects[..], [
            Effect::Daemon(DaemonEffect::LoadDemos { .. }),
            Effect::Shell(ShellEffect::OpenTerminal(target)),
        ] if *target == agent),
        "{effects:?}"
    );
    assert!(model.update(Msg::ToggleDrawer).is_empty());
}

#[test]
fn the_drawer_follows_the_selected_space() {
    let (one, two) = (workspace("w1", 1, "a", 0), workspace("w2", 2, "b", 0));
    let mut model = model_with(vec![space(one.clone()), space(two.clone())]);
    model.update(Msg::SelectSpace(one.space.id.clone()));
    model.update(Msg::ToggleDrawer);
    let opened = |effects: &[Effect]| -> Vec<TerminalTarget> {
        (effects.iter())
            .filter_map(|effect| match effect {
                Effect::Shell(ShellEffect::OpenTerminal(target)) => Some(target.clone()),
                _ => None,
            })
            .collect()
    };
    let agent_of =
        |record: &shoal_protocol::subscriptions::records::SpaceRecord| TerminalTarget::Agent {
            space: record.space.id.clone(),
        };
    let effects = model.update(Msg::SelectSpace(two.space.id.clone()));
    assert_eq!(opened(&effects), [agent_of(&two)]);
    model.update(Msg::ToggleDrawer);
    model.update(Msg::SelectSpace(one.space.id.clone()));
    assert_eq!(opened(&model.update(Msg::ToggleDrawer)), [agent_of(&one)]);
}

#[test]
fn the_palette_runs_its_selected_item() {
    let mut model = model_with(Vec::new());
    model.update(Msg::OpenPalette);
    model.update(Msg::FilterPalette("settings".to_owned()));
    model.update(Msg::RunPalette);
    assert!(model.ui.settings_open);
    assert!(model.ui.palette.is_none());
}

#[test]
fn a_changed_setting_is_saved() {
    let mut model = model_with(Vec::new());
    let effects = model.update(Msg::ChangeSetting(Change::Theme(Theme::Dark)));
    assert!(
        matches!(&effects[..], [Effect::Shell(ShellEffect::SaveSettings(saved))] if saved.theme == Theme::Dark),
        "{effects:?}"
    );
}

#[test]
fn an_accepted_start_shows_the_new_space_in_the_open_drawer_and_panel() {
    let first = workspace("w1", 1, "a", 0);
    let mut model = model_with(vec![space(first.clone())]);
    model.update(Msg::SelectSpace(first.space.id.clone()));
    model.update(Msg::ToggleDrawer);
    model.update(Msg::OpenPanel(PanelTab::Diff));
    model.update(Msg::NewThread(REPOSITORY.into()));
    model.update(Msg::EditComposer("Fix the login".to_owned()));
    model.update(Msg::SubmitComposer);
    let id = model.writes.pending().next().unwrap().id;
    let accepted = Accepted {
        created: Some("w9".into()),
        ..Accepted::default()
    };
    let effects = model.update(Msg::WriteAccepted { id, accepted });
    let new_agent = TerminalTarget::Agent { space: "w9".into() };
    assert!(
        (effects.iter()).any(|effect| matches!(effect, Effect::Shell(ShellEffect::OpenTerminal(target)) if *target == new_agent)),
        "{effects:?}"
    );
    // Its diff waits for its record, which tells whether it has a worktree.
    let reads_diff = |effects: &[DaemonEffect]| {
        (effects.iter())
            .any(|effect| matches!(effect, DaemonEffect::LoadDiff { space, .. } if *space == "w9"))
    };
    assert!(!reads_diff(&daemon(&effects)), "{effects:?}");
    let effects = daemon(&model.update(changed(space(workspace("w9", 9, "fix-login", NOW)))));
    let follows = effects.contains(&DaemonEffect::FollowSession { space: "w9".into() });
    assert!(
        reads_diff(&effects) && follows && effects.len() == 2,
        "{effects:?}"
    );
    assert!(
        model
            .update(changed(space(workspace("w9", 9, "fix-login", NOW))))
            .is_empty()
    );
}

#[test]
fn a_refused_answer_returns_to_its_question_or_else_stays_in_the_notice() {
    let asked = thread("w1", 1, 1, true, vec![post(1, "space", "Which?", 0)]);
    let question = ItemNumber {
        space: 1.into(),
        item: 1,
    };
    let mut model = model_with(vec![
        space(workspace("w1", 1, "fix", 0)),
        Record::Thread(Box::new(asked.clone())),
    ]);
    let refuse = |model: &mut Model, text: &str| {
        model.update(Msg::EditAnswer {
            thread: question,
            text: text.to_owned(),
        });
        model.update(Msg::SubmitAnswer(question));
        let id = model.writes.pending().next().unwrap().id;
        let reason = "refused".to_owned();
        model.update(Msg::WriteRefused { id, reason });
    };
    refuse(&mut model, "Left");
    assert_eq!(model.ui.answers[&question], "Left");
    model.ui.answers.clear();
    model.update(Msg::EditAnswer {
        thread: question,
        text: "Right".to_owned(),
    });
    model.update(Msg::SubmitAnswer(question));
    // Another client resolves the thread before the daemon refuses the answer.
    let removed = Update::Removed(Record::Thread(Box::new(asked)).key());
    model.update(Msg::Records {
        source: Source::local(),
        update: removed,
        at: at(NOW),
    });
    let id = model.writes.pending().next().unwrap().id;
    let reason = "the thread is resolved".to_owned();
    model.update(Msg::WriteRefused { id, reason });
    let kept = model.screen().notices.last().unwrap().kept.clone();
    assert_eq!(kept, Some(Kept::Unsent("Right".to_owned())));
}

#[test]
fn a_refused_message_to_a_removed_space_stays_in_the_notice() {
    let target = workspace("w1", 1, "fix", 0);
    let mut model = model_with(vec![space(target.clone())]);
    model.update(Msg::SelectSpace(target.space.id.clone()));
    model.update(Msg::EditComposer("hello".to_owned()));
    model.update(Msg::SubmitComposer);
    let removed = Update::Removed(space(target).key());
    model.update(Msg::Records {
        source: Source::local(),
        update: removed,
        at: at(NOW),
    });
    let id = model.writes.pending().next().unwrap().id;
    let reason = "the space is gone".to_owned();
    model.update(Msg::WriteRefused { id, reason });
    let kept = model.screen().notices.last().unwrap().kept.clone();
    assert_eq!(kept, Some(Kept::Unsent("hello".to_owned())));
    assert!(model.ui.composers.is_empty());
}

#[test]
fn text_restored_before_its_space_goes_moves_to_a_notice() {
    let target = workspace("w1", 1, "fix", 0);
    let mut model = model_with(vec![space(target.clone())]);
    model.update(Msg::SelectSpace(target.space.id.clone()));
    model.update(Msg::EditComposer("hello".to_owned()));
    model.update(Msg::SubmitComposer);
    let id = model.writes.pending().next().unwrap().id;
    let reason = "refused".to_owned();
    model.update(Msg::WriteRefused { id, reason });
    assert_eq!(model.ui.composers[&target.space.id], "hello");
    let removed = Update::Removed(space(target).key());
    model.update(Msg::Records {
        source: Source::local(),
        update: removed,
        at: at(NOW),
    });
    assert!(model.ui.composers.is_empty());
    let kept: Vec<_> = (model.screen().notices.into_iter())
        .filter_map(|notice| notice.kept)
        .collect();
    assert_eq!(kept, [Kept::Unsent("hello".to_owned())]);
}

#[test]
fn an_answer_restored_before_its_thread_closes_moves_to_a_notice() {
    let asked = thread("w1", 1, 1, true, vec![post(1, "space", "Which?", 0)]);
    let question = ItemNumber {
        space: 1.into(),
        item: 1,
    };
    let records = vec![
        space(workspace("w1", 1, "fix", 0)),
        Record::Thread(Box::new(asked.clone())),
    ];
    let mut model = model_with(records);
    model.update(Msg::EditAnswer {
        thread: question,
        text: "Left".to_owned(),
    });
    model.update(Msg::SubmitAnswer(question));
    let id = model.writes.pending().next().unwrap().id;
    let reason = "refused".to_owned();
    model.update(Msg::WriteRefused { id, reason });
    let removed = Update::Removed(Record::Thread(Box::new(asked)).key());
    model.update(Msg::Records {
        source: Source::local(),
        update: removed,
        at: at(NOW),
    });
    assert!(model.ui.answers.is_empty());
    let kept: Vec<_> = (model.screen().notices.into_iter())
        .filter_map(|notice| notice.kept)
        .collect();
    assert_eq!(kept, [Kept::Unsent("Left".to_owned())]);
}

#[test]
fn opening_a_terminal_reads_the_spaces_terminal_demos() {
    let work = workspace("w1", 1, "fix", 0);
    let mut model = model_with(vec![space(work.clone())]);
    model.update(Msg::SelectSpace(work.space.id.clone()));
    let agent = TerminalTarget::Agent {
        space: work.space.id.clone(),
    };
    let effects = model.update(Msg::OpenTerminal(agent.clone()));
    assert!(
        matches!(&effects[..], [
            Effect::Daemon(DaemonEffect::LoadDemos { .. }),
            Effect::Shell(ShellEffect::OpenTerminal(target)),
        ] if *target == agent),
        "{effects:?}"
    );
}

#[test]
fn showing_a_repositorys_items_follows_them_until_another_view_shows() {
    let mut model = model_with(Vec::new());
    let repository: shoal_ids::repository_ids::RepositoryId = REPOSITORY.parse().unwrap();
    let effects = model.update(Msg::ShowItems(repository.clone()));
    let follow = DaemonEffect::FollowOpenItems {
        repository: repository.clone(),
    };
    assert_eq!(daemon(&effects), [follow]);
    assert!(daemon(&model.update(Msg::ShowItems(repository.clone()))).is_empty());
    model.update(crate::fixtures::open_items(Vec::new(), Some(NOW), None));

    let effects = model.update(Msg::NewThread(repository.clone()));

    let stop = DaemonEffect::StopOpenItems {
        repository: repository.clone(),
    };
    assert!(daemon(&effects).contains(&stop), "{effects:?}");
    let source = model.replica.source_state(&Source::open_items(&repository));
    assert!(source.is_some_and(|state| !state.reachable));
}

#[test]
fn a_lost_subscription_to_open_items_adds_no_notice_of_its_own() {
    let mut model = model_with(Vec::new());
    let repository = REPOSITORY.parse().unwrap();
    model.update(Msg::SourceLost {
        source: Source::open_items(&repository),
        reason: "the daemon closed the connection".into(),
    });
    assert!(notices(&model).is_empty());
}

#[test]
fn the_client_follows_the_session_of_the_thread_it_shows_and_no_other() {
    let mut model = model_with(vec![
        space(workspace("w1", 1, "fix", 0)),
        space(workspace("w2", 2, "other", 0)),
    ]);
    let follow = |space: &str| DaemonEffect::FollowSession {
        space: space.into(),
    };
    assert_eq!(
        daemon(&model.update(Msg::SelectSpace("w1".into()))),
        [follow("w1")]
    );
    assert_eq!(
        daemon(&model.update(Msg::SelectSpace("w2".into()))),
        [DaemonEffect::StopSession, follow("w2")]
    );
    model.update(Msg::SessionEvents {
        space: "w1".into(),
        events: session_events(vec![replied("late")]),
    });
    assert!(model.sessions.transcript_of(&"w1".into()).is_none());
    assert_eq!(
        model
            .sessions
            .transcript_of(&"w2".into())
            .unwrap()
            .entries()
            .count(),
        0
    );
}

#[test]
fn a_space_that_goes_on_in_another_session_shows_only_that_one() {
    let mut model = model_with(vec![space(workspace("w1", 1, "fix", 0))]);
    model.update(Msg::SelectSpace("w1".into()));
    let events = |text: &str| Msg::SessionEvents {
        space: "w1".into(),
        events: session_events(vec![replied(text)]),
    };
    model.update(followed_session("w1", "one"));
    model.update(events("first"));
    model.update(followed_session("w1", "one"));
    assert_eq!(
        model
            .sessions
            .transcript_of(&"w1".into())
            .unwrap()
            .entries()
            .count(),
        1
    );
    model.update(followed_session("w1", "two"));
    assert_eq!(
        model
            .sessions
            .transcript_of(&"w1".into())
            .unwrap()
            .entries()
            .count(),
        0
    );
}

fn holding_the_end_of_a_session() -> Model {
    let mut model = model_with(vec![space(workspace("w1", 1, "fix", 0))]);
    model.update(Msg::SelectSpace("w1".into()));
    model.update(followed_session("w1", "one"));
    model.update(Msg::SessionEvents {
        space: "w1".into(),
        events: session_end(vec![replied("end")]),
    });
    model
}

fn earlier_session(model: &Model) -> Option<(bool, Option<&str>)> {
    let earlier = model.sessions.earlier(&"w1".into())?;
    Some((earlier.reading, earlier.failure))
}

#[test]
fn the_client_reads_the_page_before_what_it_holds_of_a_session_once() {
    let mut model = holding_the_end_of_a_session();
    assert_eq!(earlier_session(&model), Some((false, None)));
    let read = daemon(&model.update(Msg::ReadEarlierSession("w1".into())));
    let [DaemonEffect::ReadSessionPage { space, read }] = &read[..] else {
        panic!("expected one read: {read:?}");
    };
    assert_eq!(
        (space.as_str(), read.session.as_str(), read.page),
        ("w1", "one", agent_sessions::Page(0))
    );
    assert_eq!(earlier_session(&model), Some((true, None)));
    assert_eq!(
        daemon(&model.update(Msg::ReadEarlierSession("w1".into()))),
        []
    );
    model.update(Msg::SessionPageRead {
        space: "w1".into(),
        file: SESSION_FILE.into(),
        result: Ok(Box::new(session_page(
            SESSION_FILE,
            0,
            vec![replied("start")],
        ))),
    });
    let transcript = model.sessions.transcript_of(&"w1".into()).unwrap();
    assert_eq!(transcript.entries().count(), 2);
    assert_eq!(earlier_session(&model), None);
}

#[test]
fn a_failed_read_of_an_earlier_page_shows_and_is_offered_again() {
    let mut model = holding_the_end_of_a_session();
    model.update(Msg::ReadEarlierSession("w1".into()));
    model.update(Msg::SessionPageRead {
        space: "w1".into(),
        file: SESSION_FILE.into(),
        result: Err("the daemon closed the connection".into()),
    });
    assert_eq!(
        earlier_session(&model),
        Some((false, Some("the daemon closed the connection")))
    );
    let read = daemon(&model.update(Msg::ReadEarlierSession("w1".into())));
    assert_eq!(read.len(), 1, "{read:?}");
    assert_eq!(earlier_session(&model), Some((true, None)));
}
