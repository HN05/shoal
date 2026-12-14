use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers, MouseEvent, MouseEventKind};
use quay_core::{
    Config, Model, Msg,
    fixtures::{
        NOW, REPOSITORY, approval, at, model_with, open_item, open_items, post, pr, snapshot,
        space, thread, workspace,
    },
    messages::PanelTab,
    views::panel::Content,
};
use shoal_protocol::{subscriptions::records::Record, surfaces::Surface};

use super::{Outcome, handle};
use crate::shell::{Focus, Mode, Shell, Tab};

/// A model that shows the thread of a space with a question that waits
/// and a thread that does not.
fn shown() -> Model {
    let asked = thread("w1", 1, 1, true, vec![post(1, "space", "Which?", 0)]);
    let quiet = thread("w1", 1, 2, false, Vec::new());
    let mut model = model_with(vec![
        space(workspace("w1", 1, "fix", 0)),
        Record::Thread(Box::new(asked)),
        Record::Thread(Box::new(quiet)),
    ]);
    model.update(Msg::SelectSpace("w1".into()));
    model
}

fn in_thread() -> Shell {
    Shell {
        focus: Focus::Thread,
        ..Shell::default()
    }
}

/// Press `keys` one after another, applying what each sends, and return
/// what the last one did.
fn press(shell: &mut Shell, model: &mut Model, keys: &[KeyEvent]) -> Outcome {
    let mut outcome = Outcome::Send(Vec::new());
    for key in keys {
        outcome = handle(shell, &model.screen(), Event::Key(*key));
        if let Outcome::Send(msgs) = &outcome {
            for msg in msgs {
                model.update(msg.clone());
            }
        }
    }
    outcome
}

/// Paste `text`, applying what that sends.
fn paste(shell: &mut Shell, model: &mut Model, text: &str) {
    let Outcome::Send(msgs) = handle(shell, &model.screen(), Event::Paste(text.to_owned())) else {
        panic!("a paste quits nothing");
    };
    for msg in msgs {
        model.update(msg);
    }
}

fn typed(text: &str) -> Vec<KeyEvent> {
    (text.chars())
        .map(|character| KeyEvent::new(KeyCode::Char(character), KeyModifiers::NONE))
        .collect()
}

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn control(character: char) -> KeyEvent {
    KeyEvent::new(KeyCode::Char(character), KeyModifiers::CONTROL)
}

fn composed(model: &Model) -> String {
    match model.screen().main {
        quay_core::views::Main::Thread(view) => view.composer.text,
        main => panic!("expected a thread: {main:?}"),
    }
}

#[test]
fn a_thread_types_only_in_insert_mode() {
    let (mut shell, mut model) = (in_thread(), shown());
    press(&mut shell, &mut model, &typed("jk"));
    assert_eq!(composed(&model), "");
    press(&mut shell, &mut model, &typed("ijk"));
    assert_eq!(
        (shell.thread.mode, composed(&model).as_str()),
        (Mode::Insert, "jk")
    );
    press(&mut shell, &mut model, &[key(KeyCode::Esc)]);
    press(&mut shell, &mut model, &typed("G"));
    assert_eq!(
        (shell.thread.mode, composed(&model).as_str()),
        (Mode::Normal, "jk")
    );
}

#[test]
fn normal_mode_scrolls_by_lines_half_pages_and_to_either_end() {
    let (mut shell, mut model) = (in_thread(), shown());
    press(&mut shell, &mut model, &typed("kkj"));
    assert_eq!(shell.thread.scroll, 1);
    press(&mut shell, &mut model, &[control('u')]);
    assert_eq!(shell.thread.scroll, 11);
    press(&mut shell, &mut model, &[control('d'), control('d')]);
    assert_eq!(shell.thread.scroll, 0);
    press(&mut shell, &mut model, &typed("gg"));
    assert_eq!(shell.thread.scroll, usize::MAX);
    press(&mut shell, &mut model, &typed("G"));
    assert_eq!(shell.thread.scroll, 0);
}

#[test]
fn gt_and_g_capital_t_go_around_the_tabs_and_escape_returns_to_the_session() {
    let (mut shell, mut model) = (in_thread(), shown());
    let threads: Vec<_> = match model.screen().main {
        quay_core::views::Main::Thread(view) => view
            .threads
            .iter()
            .map(|tab| Tab::Thread(tab.thread))
            .collect(),
        main => panic!("expected a thread: {main:?}"),
    };
    press(&mut shell, &mut model, &typed("gt"));
    assert_eq!(shell.thread.tab, threads[0]);
    press(&mut shell, &mut model, &typed("gtgt"));
    assert_eq!(shell.thread.tab, Tab::Session);
    press(&mut shell, &mut model, &typed("gT"));
    assert_eq!(shell.thread.tab, threads[1]);
    press(&mut shell, &mut model, &[key(KeyCode::Esc)]);
    assert_eq!(shell.thread.tab, Tab::Session);
}

#[test]
fn a_g_that_nothing_completes_is_forgotten() {
    let (mut shell, mut model) = (in_thread(), shown());
    press(&mut shell, &mut model, &typed("gkt"));
    assert_eq!((shell.thread.tab, shell.thread.scroll), (Tab::Session, 1));
}

#[test]
fn a_thread_without_a_field_takes_the_keys_of_normal_mode() {
    let (mut shell, mut model) = (in_thread(), shown());
    press(&mut shell, &mut model, &typed("gtgti"));
    let quiet = shell.thread.tab;
    press(&mut shell, &mut model, &typed("gT"));
    assert_ne!(shell.thread.tab, quiet);
    assert_eq!(shell.thread.mode, Mode::Normal);
}

#[test]
fn an_answer_goes_to_the_thread_whose_tab_shows() {
    let (mut shell, mut model) = (in_thread(), shown());
    let mut keys = typed("gtiB");
    keys.push(key(KeyCode::Enter));
    let Outcome::Send(sent) = press(&mut shell, &mut model, &keys) else {
        panic!("expected the answer to be sent");
    };
    assert!(matches!(&sent[..], [Msg::SubmitAnswer { .. }]), "{sent:?}");
    assert_eq!(composed(&model), "");
}

/// What the user has written to the one question that waits.
fn answer(model: &Model) -> String {
    let quay_core::views::Main::Thread(view) = model.screen().main else {
        panic!("expected a thread");
    };
    match &view.requests[..] {
        [quay_core::views::thread::Request::Question(card)] => card.answer.clone(),
        requests => panic!("expected one question: {requests:?}"),
    }
}

#[test]
fn a_question_s_picks_take_the_keys_that_choose_until_the_user_writes() {
    let choices = ["Clock".to_owned(), "Gateway".to_owned()];
    let mut asking = post(1, "space", "Which?", 0);
    asking["ui"] = Surface::choices(&choices, None, None).as_json().clone();
    let mut model = model_with(vec![
        space(workspace("w1", 1, "fix", 0)),
        Record::Thread(Box::new(thread("w1", 1, 1, true, vec![asking]))),
    ]);
    model.update(Msg::SelectSpace("w1".into()));
    let mut shell = in_thread();
    press(&mut shell, &mut model, &typed("gtj"));
    assert_eq!((shell.thread.choice, shell.thread.scroll), (1, 0));
    press(&mut shell, &mut model, &typed("i1"));
    assert_eq!(answer(&model), "1");
    press(&mut shell, &mut model, &[key(KeyCode::Esc)]);
    let Outcome::Send(sent) = press(&mut shell, &mut model, &[key(KeyCode::Enter)]) else {
        panic!("expected a pick");
    };
    assert!(
        matches!(&sent[..], [Msg::Pick(pick)] if pick.action == "2"),
        "{sent:?}"
    );
}

#[test]
fn an_approval_that_waits_takes_the_keys_that_decide_it_until_the_user_writes() {
    let mut model = model_with(vec![
        space(workspace("w1", 1, "fix", 0)),
        Record::Approval(Box::new(approval("w1", 1, 2))),
    ]);
    model.update(Msg::SelectSpace("w1".into()));
    let mut shell = in_thread();
    press(&mut shell, &mut model, &typed("j"));
    assert_eq!((shell.thread.choice, shell.thread.scroll), (1, 0));
    press(&mut shell, &mut model, &typed("iy"));
    assert_eq!(composed(&model), "y");
    press(&mut shell, &mut model, &[key(KeyCode::Esc)]);
    let Outcome::Send(sent) = press(&mut shell, &mut model, &typed("y")) else {
        panic!("expected a decision");
    };
    assert!(
        matches!(&sent[..], [Msg::Decide { approve: true, .. }]),
        "{sent:?}"
    );
}

#[test]
fn normal_mode_leaves_for_the_threads_their_filter_and_the_shell() {
    let (mut shell, mut model) = (in_thread(), shown());
    press(&mut shell, &mut model, &typed("h"));
    assert_eq!(shell.focus, Focus::Sidebar);
    let mut shell = in_thread();
    press(&mut shell, &mut model, &typed("/"));
    assert!(shell.sidebar.filtering && shell.focus == Focus::Sidebar);
    let mut shell = in_thread();
    assert!(matches!(
        press(&mut shell, &mut model, &typed("q")),
        Outcome::Quit
    ));
    assert!(!matches!(
        press(&mut shell, &mut model, &typed("iq")),
        Outcome::Quit
    ));
}

#[test]
fn the_threads_move_as_in_vi_and_l_opens_one_in_normal_mode() {
    let mut model = model_with(vec![
        space(workspace("w1", 1, "fix", 0)),
        space(workspace("w2", 2, "other", 0)),
    ]);
    let mut shell = Shell::default();
    press(&mut shell, &mut model, &typed("G"));
    assert_eq!(shell.sidebar.cursor, 2);
    press(&mut shell, &mut model, &typed("gg"));
    assert_eq!(shell.sidebar.cursor, 0);
    press(&mut shell, &mut model, &typed("jl"));
    assert_eq!(
        (shell.focus, shell.thread.mode),
        (Focus::Thread, Mode::Normal)
    );
    assert!(
        matches!(model.screen().main, quay_core::views::Main::Thread(_)),
        "the thread under the cursor opens"
    );
}

/// A model that shows the PRs of a space that links two.
fn with_prs() -> Model {
    let mut model = model_with(vec![
        space(workspace("w1", 1, "fix", 0)),
        Record::Link(Box::new(pr("w1", 12, "open", serde_json::json!([])))),
        Record::Link(Box::new(pr("w1", 13, "open", serde_json::json!([])))),
    ]);
    model.update(Msg::SelectSpace("w1".into()));
    model.update(Msg::OpenPanel(PanelTab::Pr));
    model
}

#[test]
fn a_panel_s_rows_open_from_the_cursor_which_stays_among_them() {
    let (mut shell, mut model) = (in_thread(), with_prs());
    press(&mut shell, &mut model, &typed("j"));
    assert_eq!((shell.panel.cursor, shell.panel.scroll), (1, 0));
    let Outcome::Send(sent) = press(&mut shell, &mut model, &[key(KeyCode::Enter)]) else {
        panic!("expected the PR to open");
    };
    assert!(
        matches!(&sent[..], [Msg::OpenUrl(url)] if url.ends_with("/pulls/12")),
        "{sent:?}"
    );
}

#[test]
fn a_panel_without_rows_that_open_scrolls() {
    let (mut shell, mut model) = (in_thread(), with_prs());
    model.update(Msg::OpenPanel(PanelTab::Diff));
    press(&mut shell, &mut model, &typed("jj"));
    press(&mut shell, &mut model, &[control('d')]);
    press(&mut shell, &mut model, &typed("k"));
    assert_eq!((shell.panel.cursor, shell.panel.scroll), (0, 11));
    press(&mut shell, &mut model, &typed("gg"));
    assert_eq!(shell.panel.scroll, 0);
}

#[test]
fn gt_goes_around_a_panel_s_tabs_and_escape_closes_it() {
    let (mut shell, mut model) = (in_thread(), with_prs());
    press(&mut shell, &mut model, &typed("gt"));
    assert!(
        matches!(model.screen().panel.unwrap().content, Content::Diff(_)),
        "the tab after the last is the first"
    );
    press(&mut shell, &mut model, &typed("gT"));
    assert!(matches!(
        model.screen().panel.unwrap().content,
        Content::Pr(_)
    ));
    press(&mut shell, &mut model, &[key(KeyCode::Esc)]);
    assert!(model.screen().panel.is_none());
}

#[test]
fn normal_mode_opens_the_diff_the_prs_and_the_agent_s_terminal() {
    let (mut shell, mut model) = (in_thread(), shown());
    press(&mut shell, &mut model, &typed("d"));
    assert!(matches!(
        model.screen().panel.unwrap().content,
        Content::Diff(_)
    ));
    press(&mut shell, &mut model, &[key(KeyCode::Esc)]);
    press(&mut shell, &mut model, &typed("p"));
    assert!(matches!(
        model.screen().panel.unwrap().content,
        Content::Pr(_)
    ));
    press(&mut shell, &mut model, &[key(KeyCode::Esc)]);
    let Outcome::Send(sent) = press(&mut shell, &mut model, &typed("t")) else {
        panic!("expected the terminal to open");
    };
    assert!(
        matches!(&sent[..], [Msg::OpenTerminal(target)] if target.space() == "w1"),
        "{sent:?}"
    );
}

/// A model that shows the thread of a space whose agent is in `stage`.
fn with_agent(stage: shoal_protocol::space_state::AgentStage) -> Model {
    let mut target = workspace("w1", 1, "fix", 0);
    target.space.space_state.agent = stage;
    let mut model = model_with(vec![space(target)]);
    model.update(Msg::SelectSpace("w1".into()));
    model
}

#[test]
fn s_interrupts_an_agent_that_works_and_r_resumes_one_that_stopped() {
    use shoal_protocol::{space_state::AgentStage, state::AgentState};
    let sends = |stage: AgentStage, keys: &str| {
        let (mut shell, mut model) = (in_thread(), with_agent(stage));
        match press(&mut shell, &mut model, &typed(keys)) {
            Outcome::Send(sent) => sent,
            _ => panic!("{keys} sends nothing"),
        }
    };
    let working = || AgentStage::Running {
        turn: Some(AgentState::Working),
    };
    let stopped = || AgentStage::Stopped { cause: None };
    let interrupted = sends(working(), "s");
    assert!(
        matches!(&interrupted[..], [Msg::Interrupt(space)] if space == "w1"),
        "{interrupted:?}"
    );
    let resumed = sends(stopped(), "r");
    assert!(
        matches!(&resumed[..], [Msg::Resume(space)] if space == "w1"),
        "{resumed:?}"
    );
    assert!(sends(working(), "r").is_empty(), "nothing to resume");
    assert!(sends(stopped(), "s").is_empty(), "nothing to interrupt");
    let typed_s = sends(working(), "is");
    assert!(
        matches!(&typed_s[..], [Msg::EditComposer(text)] if text == "s"),
        "{typed_s:?}"
    );
}

/// A model that shows the open items of a repository with two issues.
fn with_items() -> Model {
    let mut model = model_with(vec![space(workspace("w1", 1, "fix", 0))]);
    let items = vec![
        open_item("issue", 3, "Old bug"),
        open_item("issue", 7, "New bug"),
    ];
    model.update(open_items(items, Some(NOW), None));
    model.update(Msg::ShowItems(REPOSITORY.parse().unwrap()));
    model
}

#[test]
fn an_item_opens_on_its_forge_from_the_cursor_which_stays_among_the_items() {
    let (mut shell, mut model) = (in_thread(), with_items());
    press(&mut shell, &mut model, &typed("jjj"));
    assert_eq!(shell.items.cursor, 1);
    let Outcome::Send(sent) = press(&mut shell, &mut model, &typed("o")) else {
        panic!("expected the issue to open");
    };
    assert!(
        matches!(&sent[..], [Msg::OpenUrl(url)] if url.ends_with("/3")),
        "{sent:?}"
    );
    press(&mut shell, &mut model, &typed("gg"));
    assert_eq!(shell.items.cursor, 0);
    press(&mut shell, &mut model, &typed("h"));
    assert_eq!(shell.focus, Focus::Sidebar);
}

#[test]
fn s_on_an_item_drafts_a_thread_on_it_which_x_takes_off_the_draft() {
    let (mut shell, mut model) = (in_thread(), with_items());
    let draft = |model: &Model| match model.screen().main {
        quay_core::views::Main::Draft(draft) => *draft,
        main => panic!("expected a draft: {main:?}"),
    };

    press(&mut shell, &mut model, &typed("s"));
    let item = draft(&model).item.expect("the draft starts on the item");
    assert_eq!(
        (item.label.as_str(), item.title.as_str()),
        ("Issue #7", "New bug")
    );

    press(&mut shell, &mut model, &typed("x"));
    assert_eq!(
        draft(&model).composer.text,
        "x",
        "the task takes the keys first"
    );
    press(&mut shell, &mut model, &[key(KeyCode::Tab)]);
    press(&mut shell, &mut model, &typed("x"));
    let alone = draft(&model);
    assert!(alone.item.is_none(), "{:?}", alone.item);
    assert_eq!(alone.composer.text, "x");
}

#[test]
fn enter_on_a_draft_s_item_starts_the_thread_without_a_task() {
    let (mut shell, mut model) = (in_thread(), with_items());
    press(&mut shell, &mut model, &typed("s"));
    press(
        &mut shell,
        &mut model,
        &[key(KeyCode::Tab), key(KeyCode::Enter)],
    );
    let starts = (model.writes().pending())
        .any(|pending| matches!(&pending.write, quay_core::writes::Write::Start(start) if start.item.is_some()));
    assert!(starts, "the item gives the thread its task");
}

#[test]
fn o_on_a_project_shows_its_open_items() {
    let mut model = model_with(vec![space(workspace("w1", 1, "fix", 0))]);
    let mut shell = Shell::default();
    press(&mut shell, &mut model, &typed("o"));
    assert_eq!(shell.focus, Focus::Thread);
    assert!(
        matches!(model.screen().main, quay_core::views::Main::Items(_)),
        "the project's open items show"
    );
}

#[test]
fn the_settings_change_from_the_cursor_and_close_on_escape() {
    use quay_core::views::settings::Control;
    let themed = Config {
        offers_theme: true,
        ..Config::default()
    };
    let (mut model, _) = Model::new(themed, at(NOW), None);
    model.update(snapshot(vec![space(workspace("w1", 1, "fix", 0))]));
    model.update(Msg::SelectSpace("w1".into()));
    model.update(Msg::OpenSettings);
    let mut shell = in_thread();
    let value =
        |model: &Model, row: usize| match &model.screen().settings.unwrap().rows[row].control {
            Control::Toggle { on, .. } => on.to_string(),
            Control::Choice { options } => {
                let selected = options.iter().position(|option| option.selected);
                format!("{selected:?}")
            }
        };
    let (theme, shows_done) = (value(&model, 0), value(&model, 1));
    press(&mut shell, &mut model, &typed("l"));
    assert_ne!(value(&model, 0), theme);
    press(&mut shell, &mut model, &typed("h"));
    assert_eq!(value(&model, 0), theme);
    press(&mut shell, &mut model, &typed("jjj"));
    press(&mut shell, &mut model, &[key(KeyCode::Enter)]);
    assert_ne!(value(&model, 1), shows_done);
    press(&mut shell, &mut model, &typed("i"));
    assert_eq!(composed(&model), "", "the settings take the keys");
    press(&mut shell, &mut model, &[key(KeyCode::Esc)]);
    assert!(model.screen().settings.is_none());
}

/// A model with a proposal whose space is gone, so no thread shows it.
fn with_orphaned_request() -> Model {
    use quay_core::fixtures::issue_proposal;
    let proposal = Record::Approval(Box::new(issue_proposal("w1", 1, 3)));
    let gone = space(workspace("w1", 1, "fix", 0));
    let mut model = model_with(vec![gone.clone(), proposal]);
    model.update(Msg::Records {
        source: quay_core::replica::Source::local(),
        update: shoal_protocol::subscriptions::Update::Removed(gone.key()),
        at: at(NOW),
    });
    model
}

#[test]
fn a_request_without_a_thread_is_decided_over_the_view() {
    let (mut shell, mut model) = (Shell::default(), with_orphaned_request());
    press(&mut shell, &mut model, &[control('r')]);
    assert!(shell.requests.open);
    press(&mut shell, &mut model, &typed("j"));
    assert_eq!((shell.requests.choice, shell.sidebar.cursor), (1, 0));
    let Outcome::Send(sent) = press(&mut shell, &mut model, &typed("y")) else {
        panic!("expected a decision");
    };
    assert!(
        matches!(&sent[..], [Msg::Decide { approve: true, .. }]),
        "{sent:?}"
    );
    press(&mut shell, &mut model, &[key(KeyCode::Esc)]);
    assert!(!shell.requests.open);
}

#[test]
fn ctrl_r_shows_nothing_where_no_request_waits_without_a_thread() {
    let (mut shell, mut model) = (in_thread(), shown());
    press(&mut shell, &mut model, &[control('r')]);
    assert!(!shell.requests.open);
}

/// A model that shows the thread of a space whose session it holds from
/// its second page on.
fn holding_the_end_of_a_session() -> Model {
    use quay_core::fixtures::{followed_session, replied, session_end};
    let mut model = shown();
    model.update(followed_session("w1", "one"));
    model.update(Msg::SessionEvents {
        space: "w1".into(),
        events: session_end(vec![replied("end")]),
    });
    model
}

#[test]
fn scrolling_up_from_the_top_of_the_session_reads_earlier_in_it() {
    let (mut shell, mut model) = (in_thread(), holding_the_end_of_a_session());
    let sends = |outcome: Outcome| match outcome {
        Outcome::Send(sent) => sent,
        Outcome::Quit | Outcome::Copy(_) => panic!("expected to go on"),
    };
    assert!(sends(press(&mut shell, &mut model, &typed("k"))).is_empty());
    shell.thread.at_top = true;
    assert!(sends(press(&mut shell, &mut model, &typed("j"))).is_empty());
    let sent = sends(press(&mut shell, &mut model, &typed("k")));
    assert!(
        matches!(&sent[..], [Msg::ReadEarlierSession(space)] if space.as_str() == "w1"),
        "{sent:?}"
    );
    let again = sends(press(&mut shell, &mut model, &typed("gg")));
    assert!(again.is_empty(), "the read is under way: {again:?}");
}

#[test]
fn a_threads_tab_reads_nothing_of_the_session() {
    let (mut shell, mut model) = (in_thread(), holding_the_end_of_a_session());
    press(&mut shell, &mut model, &typed("gt"));
    shell.thread.at_top = true;
    let Outcome::Send(sent) = press(&mut shell, &mut model, &typed("k")) else {
        panic!("expected to go on");
    };
    assert!(sent.is_empty(), "{sent:?}");
}

#[test]
fn n_on_a_project_drafts_a_thread_and_types_into_it() {
    let (mut shell, mut model) = (Shell::default(), shown());
    press(&mut shell, &mut model, &typed("gg"));
    press(&mut shell, &mut model, &typed("nFix it"));
    assert_eq!(shell.focus, Focus::Thread);
    let quay_core::views::Main::Draft(draft) = model.screen().main else {
        panic!("expected a draft");
    };
    assert_eq!(draft.composer.text, "Fix it");
}

#[test]
fn tab_reaches_a_draft_s_mode_and_agent_which_h_and_l_choose() {
    let (mut shell, mut model) = (Shell::default(), shown());
    press(&mut shell, &mut model, &typed("gg"));
    press(&mut shell, &mut model, &typed("nFix it"));
    model.update(Msg::StartChoicesRead {
        of: quay_core::starts::StartOf::repository(REPOSITORY.into()),
        choices: quay_core::fixtures::start_choices(&["claude", "codex"], None),
    });
    let draft = |model: &Model| match model.screen().main {
        quay_core::views::Main::Draft(draft) => *draft,
        main => panic!("expected a draft: {main:?}"),
    };
    let chosen = |model: &Model| {
        let draft = draft(model);
        (draft.mode.unwrap().chosen, draft.agent.unwrap().chosen)
    };

    press(
        &mut shell,
        &mut model,
        &[key(KeyCode::Tab), key(KeyCode::Tab)],
    );
    press(&mut shell, &mut model, &typed("l"));
    assert_eq!(chosen(&model), ("plan".to_owned(), "claude".to_owned()));

    press(&mut shell, &mut model, &[key(KeyCode::Tab)]);
    press(&mut shell, &mut model, &typed("h"));
    assert_eq!(chosen(&model), ("plan".to_owned(), "codex".to_owned()));
    let task = draft(&model).composer.text;
    assert_eq!(task, "Fix it", "the keys that choose type nothing");

    press(&mut shell, &mut model, &[key(KeyCode::Enter)]);
    assert_eq!(model.writes().pending().count(), 1);
}

#[test]
fn a_paste_into_a_thread_goes_on_typing_after_it() {
    let (mut shell, mut model) = (in_thread(), shown());
    paste(&mut shell, &mut model, "one\r\ntwo\rthree");
    press(&mut shell, &mut model, &typed("!"));
    assert_eq!(
        (shell.thread.mode, composed(&model).as_str()),
        (Mode::Insert, "one\ntwo\nthree!")
    );
}

#[test]
fn a_paste_goes_to_the_palette_while_it_lies_over_the_thread() {
    let (mut shell, mut model) = (in_thread(), shown());
    press(&mut shell, &mut model, &typed(":"));
    paste(&mut shell, &mut model, "new\nthread");
    assert_eq!(model.screen().palette.unwrap().query, "new thread");
    assert_eq!(
        (shell.thread.mode, composed(&model).as_str()),
        (Mode::Normal, "")
    );
}

#[test]
fn a_paste_goes_to_the_filter_the_user_types_and_else_not_to_the_threads() {
    let (mut shell, mut model) = (Shell::default(), shown());
    paste(&mut shell, &mut model, "fix");
    assert_eq!(model.screen().sidebar.filter, "");
    press(&mut shell, &mut model, &typed("/"));
    paste(&mut shell, &mut model, "fix");
    assert_eq!(model.screen().sidebar.filter, "fix");
    assert_eq!(composed(&model), "");
}

#[test]
fn a_paste_goes_to_no_field_a_panel_hides() {
    let (mut shell, mut model) = (in_thread(), with_prs());
    paste(&mut shell, &mut model, "text");
    assert_eq!(
        (shell.thread.mode, composed(&model).as_str()),
        (Mode::Normal, "")
    );
}

#[test]
fn running_a_palette_item_gives_the_main_view_the_keys() {
    let (mut shell, mut model) = (Shell::default(), shown());
    press(&mut shell, &mut model, &typed(":New thread"));
    press(&mut shell, &mut model, &[key(KeyCode::Enter)]);
    assert_eq!(shell.focus, Focus::Thread);
    press(&mut shell, &mut model, &typed("Fix it"));
    let quay_core::views::Main::Draft(draft) = model.screen().main else {
        panic!("expected a draft");
    };
    assert_eq!(draft.composer.text, "Fix it");
}

#[test]
fn a_palette_with_nothing_to_run_leaves_the_keys_where_they_were() {
    let (mut shell, mut model) = (Shell::default(), shown());
    press(&mut shell, &mut model, &typed(":zzqqzz"));
    press(&mut shell, &mut model, &[key(KeyCode::Enter)]);
    assert_eq!(shell.focus, Focus::Sidebar);
}

#[test]
fn a_view_with_nothing_in_it_leaves_its_keys_to_the_threads() {
    let (mut shell, mut model) = (in_thread(), model_with(Vec::new()));
    let outcome = press(&mut shell, &mut model, &typed("q"));
    assert!(matches!(outcome, Outcome::Quit), "{outcome:?}");
    assert_eq!(shell.focus, Focus::Sidebar);
}

#[test]
fn ctrl_y_copies_every_command_a_resume_left_stopped() {
    use quay_core::writes::Accepted;
    let (mut shell, mut model) = (in_thread(), shown());
    model.update(Msg::Resume("w1".into()));
    let id = model.writes().pending().next().unwrap().id;
    let accepted = Accepted {
        stopped_commands: (0..9)
            .map(|seconds| vec!["sleep".to_owned(), seconds.to_string()])
            .collect(),
        ..Accepted::default()
    };
    model.update(Msg::WriteAccepted { id, accepted });

    let outcome = press(&mut shell, &mut model, &[control('y')]);

    let Outcome::Copy(copied) = &outcome else {
        panic!("expected a copy: {outcome:?}");
    };
    assert_eq!(copied.lines().count(), 9, "{copied}");
    assert_eq!(
        copied.lines().last(),
        Some("shoal run --workspace s1 -- sleep 8")
    );
}

#[test]
fn ctrl_y_copies_what_a_notice_kept_of_what_the_user_wrote() {
    let (mut shell, mut model) = (in_thread(), shown());
    press(&mut shell, &mut model, &typed("ihello"));
    model.update(snapshot(Vec::new()));
    let outcome = press(&mut shell, &mut model, &[control('y')]);
    assert!(
        matches!(&outcome, Outcome::Copy(text) if text == "hello"),
        "{outcome:?}"
    );
    assert!(shell.copied);
    press(&mut shell, &mut model, &typed("j"));
    assert!(!shell.copied);
}

#[test]
fn ctrl_y_copies_nothing_where_no_notice_keeps_text() {
    let (mut shell, mut model) = (in_thread(), shown());
    let outcome = press(&mut shell, &mut model, &[control('y')]);
    assert!(
        matches!(&outcome, Outcome::Send(sent) if sent.is_empty()),
        "{outcome:?}"
    );
    assert!(!shell.copied);
}

#[test]
fn a_hidden_sidebar_shows_again_when_it_takes_the_keys() {
    for leave in ["h", "/"] {
        let (mut shell, mut model) = (in_thread(), shown());
        press(&mut shell, &mut model, &[control('b')]);
        assert!(!shell.sidebar.shown);
        press(&mut shell, &mut model, &typed(leave));
        assert_eq!((shell.focus, shell.sidebar.shown), (Focus::Sidebar, true));
    }
}

/// Turn the wheel, applying what that sends, and return it.
fn wheel(shell: &mut Shell, model: &mut Model, kind: MouseEventKind) -> Vec<Msg> {
    let turned = Event::Mouse(MouseEvent {
        kind,
        column: 0,
        row: 0,
        modifiers: KeyModifiers::NONE,
    });
    let Outcome::Send(msgs) = handle(shell, &model.screen(), turned) else {
        panic!("the wheel only scrolls");
    };
    for msg in &msgs {
        model.update(msg.clone());
    }
    msgs
}

#[test]
fn the_wheel_scrolls_the_panel_that_shows_in_the_thread_s_place() {
    let (mut shell, mut model) = (in_thread(), with_prs());
    model.update(Msg::OpenPanel(PanelTab::Diff));
    wheel(&mut shell, &mut model, MouseEventKind::ScrollDown);
    assert_eq!((shell.panel.scroll, shell.thread.scroll), (3, 0));
    model.update(Msg::OpenPanel(PanelTab::Pr));
    wheel(&mut shell, &mut model, MouseEventKind::ScrollDown);
    assert_eq!((shell.panel.cursor, shell.thread.scroll), (1, 0));
}

#[test]
fn the_wheel_scrolls_the_thread_and_reads_earlier_in_its_session_from_the_top() {
    let (mut shell, mut model) = (in_thread(), holding_the_end_of_a_session());
    shell.thread.at_top = true;
    let sent = wheel(&mut shell, &mut model, MouseEventKind::ScrollUp);
    assert_eq!(shell.thread.scroll, 3);
    assert!(
        matches!(&sent[..], [Msg::ReadEarlierSession(space)] if space.as_str() == "w1"),
        "{sent:?}"
    );
}

#[test]
fn the_wheel_scrolls_nothing_under_the_palette() {
    let (mut shell, mut model) = (in_thread(), shown());
    press(&mut shell, &mut model, &typed(":"));
    wheel(&mut shell, &mut model, MouseEventKind::ScrollUp);
    assert_eq!(shell.thread.scroll, 0);
}

#[test]
fn a_draft_and_a_project_s_items_take_the_keys_from_an_open_panel() {
    for (key, shows) in [("n", "a draft"), ("o", "the items")] {
        let (mut shell, mut model) = (in_thread(), with_prs());
        press(&mut shell, &mut model, &typed("hgg"));
        press(&mut shell, &mut model, &typed(key));
        let before = shell.panel.cursor;
        press(&mut shell, &mut model, &typed("j"));
        assert_eq!(shell.panel.cursor, before, "{shows} takes the keys");
        assert!(
            !matches!(model.screen().main, quay_core::views::Main::Thread(_)),
            "{shows} shows"
        );
    }
}

#[test]
fn the_shortcuts_scroll_by_the_keys_and_the_wheel_and_close_by_another_key() {
    let (mut shell, mut model) = (in_thread(), with_prs());
    press(&mut shell, &mut model, &typed("?jj"));
    wheel(&mut shell, &mut model, MouseEventKind::ScrollDown);
    assert_eq!(shell.help.map(|help| help.scroll), Some(5));
    assert_eq!(shell.thread.scroll, 0);
    press(&mut shell, &mut model, &typed("gg"));
    assert_eq!(shell.help.map(|help| help.scroll), Some(0));
    press(&mut shell, &mut model, &typed("x"));
    assert_eq!(shell.help, None);
}

fn with_alerts() -> Model {
    use quay_core::fixtures::alert;
    model_with(vec![
        space(workspace("w1", 1, "fix", 0)),
        Record::Alert(alert(1, "push_failed", "push failed")),
        Record::Alert(alert(2, "workspace_done", "fix is done")),
    ])
}

fn unread(model: &Model) -> Vec<String> {
    (model.screen().alerts.into_iter())
        .map(|alert| alert.text)
        .collect()
}

#[test]
fn the_alerts_are_marked_read_one_by_one_or_all_at_once() {
    let (mut shell, mut model) = (Shell::default(), with_alerts());
    press(&mut shell, &mut model, &[control('n')]);
    assert!(shell.alerts.open);
    press(&mut shell, &mut model, &typed("jx"));
    assert_eq!(unread(&model), ["fix is done"]);
    assert_eq!(shell.sidebar.cursor, 0);
    press(&mut shell, &mut model, &[control('n')]);
    press(&mut shell, &mut model, &typed("X"));
    assert_eq!(unread(&model), Vec::<String>::new());
    press(&mut shell, &mut model, &typed("j"));
    assert!(!shell.alerts.open);
}

#[test]
fn enter_on_an_alert_shows_its_space() {
    let (mut shell, mut model) = (Shell::default(), with_alerts());
    press(&mut shell, &mut model, &[control('n'), key(KeyCode::Enter)]);
    assert!(!shell.alerts.open);
    assert_eq!(shell.focus, Focus::Thread);
    assert!(
        matches!(model.screen().main, quay_core::views::Main::Thread(_)),
        "{:?}",
        model.screen().main
    );
}

#[test]
fn ctrl_n_shows_nothing_where_no_alert_is_unread() {
    let (mut shell, mut model) = (in_thread(), shown());
    press(&mut shell, &mut model, &[control('n')]);
    assert!(!shell.alerts.open);
}

#[test]
fn capital_d_asks_before_a_thread_is_removed_and_only_y_confirms() {
    let mut model = model_with(vec![space(workspace("w1", 1, "fix", 0))]);
    let mut shell = Shell::default();
    press(&mut shell, &mut model, &typed("jD"));
    assert!(model.screen().removal.is_some(), "the thread's row asks");

    press(&mut shell, &mut model, &typed("ky"));
    assert_eq!(shell.sidebar.cursor, 1, "the keys go to the question");
    assert!(model.writes().pending().next().is_none());

    model.update(Msg::RemovalChecked {
        space: "w1".into(),
        result: Ok(Box::new(quay_core::fixtures::removal("w1"))),
    });
    press(&mut shell, &mut model, &[key(KeyCode::Enter)]);
    assert!(model.writes().pending().next().is_none());
    press(&mut shell, &mut model, &typed("y"));
    let removes = (model.writes().pending())
        .any(|pending| matches!(pending.write, quay_core::writes::Write::Remove { .. }));
    assert!(removes, "y confirms the checked removal");
    assert!(model.screen().removal.is_none());
}

/// A shell and a model that ask to remove a thread the daemon checked.
fn asked_to_remove() -> (Shell, Model) {
    let (mut shell, mut model) = (in_thread(), shown());
    press(&mut shell, &mut model, &typed("D"));
    model.update(Msg::RemovalChecked {
        space: "w1".into(),
        result: Ok(Box::new(quay_core::fixtures::removal("w1"))),
    });
    (shell, model)
}

#[test]
fn a_modified_y_confirms_no_removal() {
    let (mut shell, mut model) = asked_to_remove();
    press(&mut shell, &mut model, &[control('y')]);
    assert!(model.screen().removal.is_some());
    assert!(model.writes().pending().next().is_none());
}

#[test]
fn y_confirms_a_removal_a_frame_cut_off_only_once_its_end_showed() {
    use crate::ui::{Drawn, OverlayDrawn};
    let (mut shell, mut model) = asked_to_remove();
    let cut_off = Drawn {
        overlay: Some(OverlayDrawn::Removal { hidden: 2 }),
        ..Drawn::default()
    };
    shell.fit(cut_off);
    press(&mut shell, &mut model, &typed("y"));
    assert!(model.writes().pending().next().is_none());

    press(&mut shell, &mut model, &typed("jj"));
    shell.fit(cut_off);
    press(&mut shell, &mut model, &typed("y"));
    assert!(model.writes().pending().next().is_some());
}

#[test]
fn escape_keeps_the_thread_a_removal_asked_about() {
    let (mut shell, mut model) = (in_thread(), shown());
    press(&mut shell, &mut model, &typed("D"));
    assert!(model.screen().removal.is_some(), "an open thread asks");
    press(&mut shell, &mut model, &[key(KeyCode::Esc)]);
    assert!(model.screen().removal.is_none());
    assert_eq!(shell.focus, Focus::Thread);
}
