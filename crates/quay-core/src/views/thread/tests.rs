use serde_json::json;
use shoal_protocol::{
    progress::Progress, space_state::AgentStage, state::AgentState, subscriptions::records::Record,
};

use super::{
    Author, Content, PlanStep, Request, Said, StepState, ThreadView, TimelineItem, WorkState, plan,
};
use crate::{
    Msg,
    fixtures::{
        NOW, REPOSITORY, answered, approval, called, changed, followed_session, issue_proposal,
        message, model_with, post, prompted, replied, session_end, session_events, space,
        start_choices, thread, workspace,
    },
    model::Model,
    views::Main,
};

fn thread_view(model: &Model) -> ThreadView {
    match model.screen().main {
        Main::Thread(view) => *view,
        main => panic!("expected a thread: {main:?}"),
    }
}

fn said(item: &TimelineItem) -> &Said {
    match &item.content {
        Content::Said(said) => said,
        content => panic!("expected something said: {content:?}"),
    }
}

fn selected(records: Vec<Record>) -> Model {
    let mut model = model_with(records);
    model.update(Msg::SelectSpace("w1".into()));
    model
}

#[test]
fn the_timeline_orders_what_was_said_with_pending_writes_last() {
    let target = workspace("w1", 1, "fix", 0);
    let asked = thread("w1", 1, 1, true, vec![post(1, "space", "Which?", NOW - 50)]);
    let mut model = selected(vec![
        space(target.clone()),
        Record::Thread(Box::new(asked)),
        Record::Alert(message(7, &target, "Start", NOW - 100)),
    ]);
    model.update(Msg::EditComposer("Later".to_owned()));
    model.update(Msg::SubmitComposer);
    let timeline = thread_view(&model).timeline;
    let said: Vec<_> = timeline.iter().map(said).collect();
    let said: Vec<_> = (said.iter())
        .map(|said| (said.author.clone(), said.text.as_str(), said.pending))
        .collect();
    assert_eq!(
        said,
        [
            (Author::User, "Start", false),
            (Author::Space("cache".to_owned()), "Which?", false),
            (Author::User, "Later", true),
        ]
    );
    assert_eq!(said[1].0, Author::Space("cache".to_owned()));
    assert_eq!(
        self::said(&timeline[1]).context.as_deref(),
        Some("1.1 Which layout?")
    );
}

#[test]
fn an_approval_offers_its_decisions_until_one_is_pending() {
    let mut model = selected(vec![
        space(workspace("w1", 1, "fix", 0)),
        Record::Approval(Box::new(approval("w1", 1, 2))),
    ]);
    let [Request::Approval(card)] = &thread_view(&model).requests[..] else {
        panic!("expected one approval");
    };
    let labels: Vec<_> = card
        .actions
        .iter()
        .map(|action| action.label.as_str())
        .collect();
    assert_eq!(labels, ["Approve", "Deny"]);
    model.update(card.actions[1].msg.clone());
    let [Request::Approval(card)] = &thread_view(&model).requests[..] else {
        panic!("expected one approval");
    };
    assert_eq!(card.deciding, Some(false));
    assert!(card.actions.is_empty());
}

#[test]
fn a_question_shows_the_spaces_latest_post_and_the_answer_being_written() {
    let asked = thread(
        "w1",
        1,
        1,
        true,
        vec![
            post(1, "space", "First?", 0),
            post(2, "user", "Hm", 1),
            post(3, "space", "Second?", 2),
        ],
    );
    let mut model = selected(vec![
        space(workspace("w1", 1, "fix", 0)),
        Record::Thread(Box::new(asked)),
    ]);
    let thread_number = shoal_protocol::item_numbers::ItemNumber {
        space: 1.into(),
        item: 1,
    };
    model.update(Msg::EditAnswer {
        thread: thread_number,
        text: "Yes".to_owned(),
    });
    let [Request::Question(card)] = &thread_view(&model).requests[..] else {
        panic!("expected one question");
    };
    assert_eq!(
        (card.prompt.as_str(), card.answer.as_str()),
        ("Second?", "Yes")
    );
    model.update(card.submit.clone().unwrap().msg);
    let [Request::Question(card)] = &thread_view(&model).requests[..] else {
        panic!("expected one question");
    };
    assert_eq!(card.sending, ["Yes"]);
    assert!(card.submit.is_none());
}

/// A thread of space 1 that the user holds, whose only post offers
/// `choices` and recommends the first for `reason`.
fn offering(choices: &[&str], reason: &str) -> Record {
    let choices: Vec<String> = choices.iter().map(ToString::to_string).collect();
    let surface = shoal_protocol::surfaces::Surface::choices(
        &choices,
        choices.first().map(String::as_str),
        Some(reason),
    );
    let mut asking = post(1, "space", "Which storage?", 0);
    asking["ui"] = surface.as_json().clone();
    Record::Thread(Box::new(thread("w1", 1, 1, true, vec![asking])))
}

fn question(model: &Model) -> super::QuestionCard {
    match &thread_view(model).requests[..] {
        [Request::Question(card)] => card.clone(),
        requests => panic!("expected one question: {requests:?}"),
    }
}

#[test]
fn a_question_offers_what_its_surface_does_until_the_user_picks() {
    let mut model = selected(vec![
        space(workspace("w1", 1, "fix", 0)),
        offering(&["SQLite", "Postgres"], "No server to run"),
    ]);
    let card = question(&model);
    let offered: Vec<_> = (card.offered.iter())
        .map(|offered| (offered.pick.label.as_str(), offered.recommended))
        .collect();
    assert_eq!(offered, [("SQLite", true), ("Postgres", false)]);
    assert_eq!(card.notes, ["Reason: No server to run"]);
    model.update(card.offered[1].pick.msg.clone());
    let picking = question(&model);
    assert!(picking.offered.is_empty(), "{:?}", picking.offered);
    assert_eq!(picking.sending, ["Postgres"]);
    model.update(card.offered[0].pick.msg.clone());
    assert_eq!(model.writes.pending().count(), 1);
}

#[test]
fn a_question_offers_nothing_of_a_surface_the_user_answered() {
    let Record::Thread(mut asked) = offering(&["SQLite", "Postgres"], "No server to run") else {
        unreachable!();
    };
    let mut answer = post(2, "user", "SQLite", 1);
    answer["answer"] = json!({"post": 1, "action": "1"});
    let again = post(3, "space", "With which schema?", 2);
    (asked.posts).extend([answer, again].map(|post| serde_json::from_value(post).unwrap()));
    let model = selected(vec![
        space(workspace("w1", 1, "fix", 0)),
        Record::Thread(asked),
    ]);
    let card = question(&model);
    assert_eq!(card.prompt, "With which schema?");
    assert!(card.offered.is_empty() && card.notes.is_empty());
}

#[test]
fn the_composer_sends_only_text() {
    let mut model = selected(vec![space(workspace("w1", 1, "fix", 0))]);
    assert!(thread_view(&model).composer.send.is_none());
    model.update(Msg::EditComposer("Go".to_owned()));
    assert!(thread_view(&model).composer.send.is_some());
}

#[test]
fn the_header_interrupts_a_working_agent_and_resumes_one_that_stopped_or_failed() {
    let offered = |agent: AgentStage| {
        let mut target = workspace("w1", 1, "fix", 0);
        target.space.space_state.agent = agent;
        let header = thread_view(&selected(vec![space(target)])).header;
        (header.actions.into_iter())
            .find(|action| matches!(action.msg, Msg::Interrupt(_) | Msg::Resume(_)))
            .map(|action| action.label)
    };
    let running = |turn| AgentStage::Running { turn };
    let working = offered(running(Some(AgentState::Working)));
    assert_eq!(working.as_deref(), Some("Interrupt"));
    assert_eq!(offered(running(Some(AgentState::Waiting))), None);
    assert_eq!(offered(running(None)), None);
    let stopped = offered(AgentStage::Stopped { cause: None });
    assert_eq!(stopped.as_deref(), Some("Resume"));
    assert_eq!(offered(AgentStage::Failed).as_deref(), Some("Resume"));
    assert_eq!(offered(AgentStage::None), None);
}

#[test]
fn the_header_offers_a_diff_only_for_a_workspace() {
    let mut chat = crate::fixtures::chat("w1", 1, 0);
    chat.space.repository = Some(shoal_protocol::model::SpaceRepository::without_worktree(
        REPOSITORY.into(),
    ));
    let labels = |model: &Model| -> Vec<String> {
        (thread_view(model).header.actions.iter())
            .map(|action| action.label.clone())
            .collect()
    };
    assert_eq!(
        labels(&selected(vec![space(chat)])),
        ["Open terminal", "Pull request", "Remove"]
    );
    let workspace = selected(vec![space(workspace("w1", 1, "fix", 0))]);
    assert_eq!(
        labels(&workspace),
        ["Open terminal", "Diff", "Pull request", "Remove"]
    );
    assert_eq!(
        thread_view(&workspace).toolbar.branch.as_deref(),
        Some("fix")
    );
}

#[test]
fn a_draft_on_an_item_names_it_and_starts_without_a_task_or_a_branch() {
    let mut model = model_with(Vec::new());
    model.update(Msg::NewThreadOn {
        repository: REPOSITORY.into(),
        item: crate::starts::TitledItem {
            item: crate::starts::StartItem::Pr(9),
            title: "Fix the login".to_owned(),
        },
    });
    let draft = |model: &Model| match model.screen().main {
        Main::Draft(view) => *view,
        main => panic!("expected a draft: {main:?}"),
    };

    let on_item = draft(&model);
    let item = on_item.item.expect("the draft names its item");
    assert_eq!(
        (item.label.as_str(), item.title.as_str()),
        ("PR #9", "Fix the login")
    );
    assert!(on_item.composer.send.is_some() && !on_item.takes_branch);

    model.update(item.detach.expect("a draft detaches its item").msg);
    let alone = draft(&model);
    assert!(alone.item.is_none() && alone.takes_branch);
    assert!(alone.composer.send.is_none(), "it has no task to start on");
}

#[test]
fn a_draft_starts_once_it_has_a_task() {
    let mut model = model_with(Vec::new());
    model.update(Msg::NewThread(REPOSITORY.into()));
    let draft = |model: &Model| match model.screen().main {
        Main::Draft(view) => *view,
        main => panic!("expected a draft: {main:?}"),
    };
    assert!(draft(&model).composer.send.is_none());
    model.update(Msg::EditComposer("Fix it".to_owned()));
    assert!(draft(&model).composer.send.is_some());
    model.update(Msg::EditBranch("fix-it".to_owned()));
    model.update(Msg::SubmitComposer);
    let starting = draft(&model);
    assert!(starting.starting && starting.composer.send.is_none());
    assert_eq!(starting.branch, "fix-it");
}

#[test]
fn a_draft_offers_the_modes_and_agents_read_for_its_repository() {
    let mut model = model_with(Vec::new());
    model.update(Msg::NewThread(REPOSITORY.into()));
    let draft = |model: &Model| match model.screen().main {
        Main::Draft(view) => *view,
        main => panic!("expected a draft: {main:?}"),
    };
    let unread = draft(&model);
    assert!(unread.mode.is_none() && unread.agent.is_none() && unread.takes_branch);

    model.update(Msg::StartChoicesRead {
        of: crate::starts::StartOf::repository(REPOSITORY.into()),
        choices: start_choices(&["claude", "codex"], Some("codex")),
    });

    let offered = draft(&model);
    let (mode, agent) = (offered.mode.unwrap(), offered.agent.unwrap());
    let labels = |options: &[crate::views::Action]| -> Vec<String> {
        options.iter().map(|option| option.label.clone()).collect()
    };
    assert_eq!(
        (mode.chosen.as_str(), labels(&mode.options)),
        ("worker", vec!["worker".to_owned(), "plan".to_owned()])
    );
    assert_eq!(
        (agent.chosen.as_str(), labels(&agent.options)),
        ("codex", vec!["claude".to_owned(), "codex".to_owned()])
    );
    assert_eq!(agent.next().map(|next| next.label.as_str()), Some("claude"));
    assert_eq!(
        mode.previous().map(|next| next.label.as_str()),
        Some("plan")
    );

    model.update(mode.next().unwrap().msg.clone());

    let planned = draft(&model);
    assert_eq!(planned.mode.unwrap().chosen, "plan");
    assert!(!planned.takes_branch);
}

#[test]
fn a_plan_card_marks_each_step() {
    let progress: Progress = serde_json::from_value(json!({
        "status": "Testing",
        "steps": [
            {"name": "Read", "done": true},
            {"name": "Write", "done": false},
            {"name": "Ship", "done": false, "blockers": [
                {"kind": "issue", "target": "https://x/1", "name": "#1", "reason": "CI is down"},
            ]},
            {"name": "Rest", "done": false},
        ],
        "current": 2,
        "updated_at": 0,
    }))
    .unwrap();
    let card = plan::card(&progress).unwrap();
    assert_eq!(card.summary, "1 of 4 done");
    let states: Vec<_> = card.steps.iter().map(|step| step.state).collect();
    assert_eq!(
        states,
        [
            StepState::Done,
            StepState::Current,
            StepState::Blocked,
            StepState::Pending
        ]
    );
    assert_eq!(
        card.steps[2],
        PlanStep {
            name: "Ship".to_owned(),
            state: StepState::Blocked,
            blockers: vec!["#1: CI is down".to_owned()],
        }
    );
}

#[test]
fn progress_without_steps_shows_no_plan() {
    let progress: Progress = serde_json::from_value(
        json!({"status": "Reading", "steps": [], "current": null, "updated_at": 0}),
    )
    .unwrap();
    assert!(plan::card(&progress).is_none());
}

#[test]
fn an_approval_says_what_approving_it_does() {
    let model = selected(vec![
        space(workspace("w1", 1, "fix", 0)),
        Record::Approval(Box::new(issue_proposal("w1", 1, 3))),
    ]);
    let [Request::Approval(card)] = &thread_view(&model).requests[..] else {
        panic!("expected one approval");
    };
    assert_eq!(card.title, "open issue \"Fix login\"");
    assert_eq!(card.body.as_deref(), Some("Login fails on Safari."));
    assert_eq!(card.warnings, ["No type label"]);
}

#[test]
fn a_proposal_outlives_its_space_on_the_screen() {
    let proposal = Record::Approval(Box::new(issue_proposal("w1", 1, 3)));
    let mut model = model_with(vec![space(workspace("w1", 1, "fix", 0)), proposal.clone()]);
    assert!(model.screen().requests_without_space.is_empty());
    let removed =
        shoal_protocol::subscriptions::Update::Removed(space(workspace("w1", 1, "fix", 0)).key());
    model.update(Msg::Records {
        source: crate::replica::Source::local(),
        update: removed,
        at: crate::fixtures::at(NOW),
    });
    let orphaned = model.screen().requests_without_space;
    let titles: Vec<_> = orphaned.iter().map(|card| card.title.as_str()).collect();
    assert_eq!(titles, ["open issue \"Fix login\""]);
    assert_eq!(orphaned[0].actions.len(), 2);
}

#[test]
fn an_approved_push_shows_while_it_runs_and_offers_its_decision_again_if_it_fails() {
    let request = approval("w1", 1, 2);
    let mut model = selected(vec![
        space(workspace("w1", 1, "fix", 0)),
        Record::Approval(Box::new(request.clone())),
    ]);
    let card = |model: &Model| match &thread_view(model).requests[..] {
        [Request::Approval(card)] => card.clone(),
        requests => panic!("expected one approval: {requests:?}"),
    };
    let mut pushing = request.clone();
    pushing.operation = Some("push-1".to_owned());
    model.update(changed(Record::Approval(Box::new(pushing))));
    let running = card(&model);
    assert!(running.running && running.actions.is_empty());
    model.update(changed(Record::Approval(Box::new(request))));
    let again = card(&model);
    assert!(!again.running && again.actions.len() == 2);
}

#[test]
fn a_decision_the_daemon_started_settles_though_no_update_showed_it_running() {
    let request = approval("w1", 1, 2);
    let mut model = selected(vec![
        space(workspace("w1", 1, "fix", 0)),
        Record::Approval(Box::new(request.clone())),
    ]);
    let [Request::Approval(card)] = &thread_view(&model).requests[..] else {
        panic!("expected one approval");
    };
    model.update(card.actions[0].msg.clone());
    let id = model.writes().pending().next().unwrap().id;
    let accepted = crate::writes::Accepted {
        started: true,
        ..crate::writes::Accepted::default()
    };
    model.update(Msg::WriteAccepted { id, accepted });
    // The push failed before any update showed it running.
    model.update(changed(Record::Approval(Box::new(request))));
    assert_eq!(model.writes().pending().count(), 0);
    let [Request::Approval(card)] = &thread_view(&model).requests[..] else {
        panic!("expected one approval");
    };
    assert_eq!(card.actions.len(), 2);
}

fn session(model: &mut Model, kinds: Vec<serde_json::Value>) {
    model.update(Msg::SessionEvents {
        space: "w1".into(),
        events: session_events(kinds),
    });
}

/// The workspace `w1`, whose agent is at `stage`.
fn at_stage(stage: AgentStage) -> Record {
    let mut record = workspace("w1", 1, "fix", 0);
    record.space.space_state.agent = stage;
    space(record)
}

const WORKING: AgentStage = AgentStage::Running {
    turn: Some(AgentState::Working),
};

#[test]
fn the_session_shows_what_was_said_with_the_calls_between_as_work() {
    let mut model = selected(vec![at_stage(WORKING)]);
    model.update(followed_session("w1", "one"));
    session(
        &mut model,
        vec![
            prompted("Fix it"),
            called("a", "Read", json!({"file_path": "/work/a.rs"})),
            called("b", "Read", json!({"file_path": "/work/b.rs"})),
            answered("a", "", false),
            answered("b", "", false),
            replied("Found it"),
            called("c", "Bash", json!({"command": "cargo test"})),
        ],
    );
    let view = thread_view(&model);
    let shown: Vec<String> = (view.timeline.iter())
        .map(|item| match &item.content {
            Content::Prompt(text) => format!("prompt {text}"),
            Content::Reply(text) => format!("reply {text}"),
            Content::Work(work) => format!("{:?} {} {}", work.state, work.verb, work.subject),
            content => panic!("unexpected: {content:?}"),
        })
        .collect();
    assert_eq!(
        shown,
        [
            "prompt Fix it",
            "Done Explored ",
            "reply Found it",
            "Running Running cargo test"
        ]
    );
    let keys: std::collections::BTreeSet<_> = view.timeline.iter().map(|item| &item.key).collect();
    assert_eq!(keys.len(), view.timeline.len());
}

#[test]
fn a_call_without_a_result_no_longer_runs_once_the_agent_is_prompted_again() {
    let mut model = selected(vec![at_stage(WORKING)]);
    session(
        &mut model,
        vec![
            called("a", "Bash", json!({"command": "sleep 99"})),
            prompted("Stop"),
            called("b", "Bash", json!({"command": "true"})),
            answered("b", "", false),
        ],
    );
    let states: Vec<_> = (thread_view(&model).timeline.iter())
        .filter_map(|item| match &item.content {
            Content::Work(work) => Some(work.state),
            _ => None,
        })
        .collect();
    assert_eq!(states, [WorkState::Done, WorkState::Done]);
}

/// The state of the call a session makes without a result, with the agent
/// at `stage` and `after` as what the session holds after the call.
fn unanswered_call(stage: AgentStage, after: Vec<serde_json::Value>) -> WorkState {
    let mut model = selected(vec![at_stage(stage)]);
    let sleep = called("a", "Bash", json!({"command": "sleep 99"}));
    let entries = [prompted("Wait"), sleep].into_iter().chain(after);
    session(&mut model, entries.collect());
    let timeline = thread_view(&model).timeline;
    let mut works = timeline.iter().filter_map(|item| match &item.content {
        Content::Work(work) => Some(work.state),
        _ => None,
    });
    works.next().expect("the call shows as work")
}

#[test]
fn a_call_without_a_result_runs_only_while_the_agent_can_be_in_its_turn() {
    let last = |stage| unanswered_call(stage, Vec::new());
    let running = |turn| AgentStage::Running { turn };
    assert_eq!(last(WORKING), WorkState::Running);
    assert_eq!(
        last(running(Some(AgentState::Waiting))),
        WorkState::Running,
        "a call can wait for its approval"
    );
    assert_eq!(
        last(running(None)),
        WorkState::Running,
        "no hook reports this agent's turns"
    );
    assert_eq!(last(running(Some(AgentState::Idle))), WorkState::Done);
    assert_eq!(last(AgentStage::Stopped { cause: None }), WorkState::Done);
}

#[test]
fn a_call_the_agent_spoke_after_ends_with_its_turn_too() {
    let spoken_after = |stage| unanswered_call(stage, vec![replied("Giving up")]);
    assert_eq!(spoken_after(WORKING), WorkState::Running);
    assert_eq!(
        spoken_after(AgentStage::Stopped { cause: None }),
        WorkState::Done
    );
}

#[test]
fn the_view_tells_the_latest_responses_context_and_why_the_session_is_lost() {
    let mut worked = workspace("w1", 1, "fix", 0);
    worked.space.agent = Some("claude".into());
    let mut model = selected(vec![space(worked)]);
    session(
        &mut model,
        vec![
            json!({"type": "usage", "model": "fable", "input": 182_400, "cache_read": 0,
            "cache_write": 0, "cache_write_1h": 0, "output": 1, "reasoning": 0}),
        ],
    );
    model.update(Msg::SessionLost {
        space: "w1".into(),
        reason: "the daemon went".to_owned(),
    });
    let view = thread_view(&model);
    let usage = view.usage.unwrap();
    assert_eq!(
        (usage.model.as_deref(), usage.context.as_str()),
        (Some("fable"), "182k")
    );
    assert_eq!(view.session_lost.as_deref(), Some("the daemon went"));
    model.update(followed_session("w1", "one"));
    assert_eq!(thread_view(&model).session_lost, None);
}

#[test]
fn an_agent_queued_for_its_first_launch_misses_no_session() {
    use shoal_protocol::{
        space_state::{PendingStart, SpaceSnapshot, SpaceState, StartKind},
        state::{QueueState, WorkspaceState},
    };
    let queued = |kind| {
        let mut snapshot = SpaceSnapshot::workspace(WorkspaceState::Ready);
        snapshot.agent.queued = Some(PendingStart {
            kind,
            state: QueueState::Queued,
        });
        let mut waiting = workspace("w1", 1, "fix", 0);
        waiting.space.agent = Some("claude".into());
        waiting.space.space_state = SpaceState::of(&snapshot);
        let mut model = selected(vec![space(waiting)]);
        model.update(Msg::SessionLost {
            space: "w1".into(),
            reason: "no agent reported a session yet".to_owned(),
        });
        thread_view(&model).session_lost
    };
    assert_eq!(queued(StartKind::Launch), None);
    assert!(queued(StartKind::Restore).is_some());
}

#[test]
fn a_message_the_session_shows_as_a_prompt_shows_once() {
    let target = workspace("w1", 1, "fix", 0);
    let mut model = selected(vec![
        space(target.clone()),
        Record::Alert(message(7, &target, "Start there", NOW - 100)),
        Record::Alert(message(8, &target, "Not read yet", NOW - 50)),
    ]);
    session(&mut model, vec![prompted("From the user: Start there")]);
    let shown: Vec<String> = (thread_view(&model).timeline.iter())
        .map(|item| match &item.content {
            Content::Prompt(text) => format!("prompt {text}"),
            Content::Said(said) => format!("said {}", said.text),
            content => panic!("unexpected: {content:?}"),
        })
        .collect();
    assert_eq!(
        shown,
        ["prompt From the user: Start there", "said Not read yet"]
    );
}

#[test]
fn a_space_without_an_agent_misses_no_session() {
    let mut model = selected(vec![space(workspace("w1", 1, "fix", 0))]);
    model.update(Msg::SessionLost {
        space: "w1".into(),
        reason: "no agent reported a session".to_owned(),
    });
    assert_eq!(thread_view(&model).session_lost, None);
}

#[test]
fn a_session_held_from_its_end_offers_to_read_what_comes_before() {
    let mut model = selected(vec![space(workspace("w1", 1, "fix", 0))]);
    assert!(thread_view(&model).earlier.is_none());
    model.update(followed_session("w1", "one"));
    model.update(Msg::SessionEvents {
        space: "w1".into(),
        events: session_end(vec![replied("end")]),
    });
    let earlier = thread_view(&model).earlier.unwrap();
    assert!(!earlier.reading && earlier.failure.is_none(), "{earlier:?}");
    assert!(
        matches!(&earlier.read, Msg::ReadEarlierSession(space) if space.as_str() == "w1"),
        "{earlier:?}"
    );
    model.update(earlier.read);
    assert!(thread_view(&model).earlier.unwrap().reading);
}
