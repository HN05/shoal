use quay_core::{
    Model, Msg,
    fixtures::{model_with, post, space, thread, workspace},
};
use ratatui::{Terminal, backend::TestBackend, style::Color};
use shoal_protocol::{subscriptions::records::Record, surfaces::Surface};

use super::{Palette, draw};
use crate::shell::{Focus, Shell, Tab};

/// A model that shows the thread of a space with a question that waits and
/// a thread the user answered.
fn shown() -> Model {
    let asked = thread("w1", 1, 1, true, vec![post(1, "space", "Which?", 0)]);
    let answered = thread(
        "w1",
        1,
        2,
        false,
        vec![
            post(2, "space", "Keeping it.", 0),
            post(3, "user", "Fine.", 0),
        ],
    );
    let mut model = model_with(vec![
        space(workspace("w1", 1, "fix", 0)),
        Record::Thread(Box::new(asked)),
        Record::Thread(Box::new(answered)),
    ]);
    model.update(Msg::SelectSpace("w1".into()));
    model
}

/// What a terminal of `columns` by `rows` shows of `model` under `shell`.
fn screen(model: &Model, shell: &Shell, columns: u16, rows: u16) -> String {
    let mut terminal = Terminal::new(TestBackend::new(columns, rows)).unwrap();
    terminal
        .draw(|frame| {
            draw(frame, &model.screen(), shell);
        })
        .unwrap();
    let buffer = terminal.backend().buffer();
    (0..rows)
        .map(|row| {
            let line: String = (0..columns)
                .map(|column| buffer[(column, row)].symbol())
                .collect();
            format!("{}\n", line.trim_end())
        })
        .collect()
}

fn tabs(model: &Model) -> Vec<Tab> {
    let mut tabs = vec![Tab::Session];
    if let quay_core::views::Main::Thread(view) = model.screen().main {
        tabs.extend(view.threads.iter().map(|tab| Tab::Thread(tab.thread)));
    }
    tabs
}

fn filled() -> Palette {
    Palette::over(Some((30, 30, 46)))
}

#[test]
fn every_tab_draws_at_every_size_with_and_without_fills() {
    let model = shown();
    for palette in [Palette::default(), filled()] {
        for tab in tabs(&model) {
            for (columns, rows) in [(1, 1), (8, 3), (20, 6), (40, 10), (66, 30), (120, 40)] {
                let mut shell = Shell {
                    focus: Focus::Thread,
                    palette,
                    ..Shell::default()
                };
                shell.thread.show(tab);
                screen(&model, &shell, columns, rows);
                shell.show_help();
                screen(&model, &shell, columns, rows);
            }
        }
    }
}

#[test]
fn a_thread_tab_shows_its_posts_and_the_session_tab_does_not() {
    let model = shown();
    let mut shell = Shell {
        focus: Focus::Thread,
        ..Shell::default()
    };
    let session = screen(&model, &shell, 80, 24);
    assert!(!session.contains("Keeping it."), "{session}");
    shell.thread.show(tabs(&model)[2]);
    let answered = screen(&model, &shell, 80, 24);
    assert!(
        answered.contains("Keeping it.") && answered.contains("Fine."),
        "{answered}"
    );
}

/// The fewest rows at which a thread with tabs has a line for its pane.
const SHORTEST_WITH_A_PANE: u16 = 9;

#[test]
fn a_short_terminal_shows_the_marked_pick_of_a_long_list() {
    let choices: Vec<String> = (1..=20).map(|number| format!("Option {number}")).collect();
    let mut asking = post(1, "space", "Which?", 0);
    asking["ui"] = Surface::choices(&choices, None, None).as_json().clone();
    let mut model = model_with(vec![
        space(workspace("w1", 1, "fix", 0)),
        Record::Thread(Box::new(thread("w1", 1, 1, true, vec![asking]))),
    ]);
    model.update(Msg::SelectSpace("w1".into()));
    let mut shell = Shell {
        focus: Focus::Thread,
        ..Shell::default()
    };
    shell.thread.show(tabs(&model)[1]);
    for rows in SHORTEST_WITH_A_PANE..=18 {
        shell.thread.choice = 0;
        let first = screen(&model, &shell, 80, rows);
        assert!(first.contains("› 1. Option 1"), "{rows} rows:\n{first}");
        shell.thread.choice = 19;
        let last = screen(&model, &shell, 80, rows);
        assert!(last.contains("› 20. Option 20"), "{rows} rows:\n{last}");
    }
}

#[test]
fn a_surface_that_only_takes_values_shows_as_text_over_the_answer() {
    let mut asking = post(1, "space", "Who orders?", 0);
    asking["ui"] = serde_json::json!({
        "version": "1.0",
        "createSurface": {
            "surfaceId": "form",
            "components": [
                {"id": "root", "component": "Column", "children": ["name", "ok"]},
                {"id": "name", "component": "TextField", "label": "Name",
                 "value": {"@path": "/name"}},
                {"id": "ok", "component": "Button", "child": "ok-label",
                 "action": {"event": {"name": "submit",
                     "context": {"name": {"@path": "/name"}}}}},
                {"id": "ok-label", "component": "Text", "text": "Order"},
            ],
            "dataModel": {"name": ""},
        },
    });
    let mut model = model_with(vec![
        space(workspace("w1", 1, "fix", 0)),
        Record::Thread(Box::new(thread("w1", 1, 1, true, vec![asking]))),
    ]);
    model.update(Msg::SelectSpace("w1".into()));
    let mut shell = Shell {
        focus: Focus::Thread,
        ..Shell::default()
    };
    shell.thread.show(tabs(&model)[1]);
    let form = screen(&model, &shell, 80, 24);
    assert!(
        form.contains("Name: …") && form.contains("Answer the agent"),
        "{form}"
    );
}

#[test]
fn the_footer_names_the_key_that_interrupts_or_resumes_the_agent() {
    use shoal_protocol::{space_state::AgentStage, state::AgentState};
    let footer = |stage: AgentStage| {
        let mut target = workspace("w1", 1, "fix", 0);
        target.space.space_state.agent = stage;
        let mut model = model_with(vec![space(target)]);
        model.update(Msg::SelectSpace("w1".into()));
        let shell = Shell {
            focus: Focus::Thread,
            ..Shell::default()
        };
        let shown = screen(&model, &shell, 120, 20);
        shown.lines().last().unwrap().to_owned()
    };
    let working = footer(AgentStage::Running {
        turn: Some(AgentState::Working),
    });
    assert!(working.contains("s interrupt   i write"), "{working}");
    let stopped = footer(AgentStage::Stopped { cause: None });
    assert!(stopped.contains("r resume   i write"), "{stopped}");
    let idle = footer(AgentStage::None);
    assert!(idle.contains("NORMAL   i write"), "{idle}");
}

#[test]
fn a_short_terminal_names_the_key_that_copies_the_commands_it_cuts_off() {
    use quay_core::writes::Accepted;
    use shoal_protocol::space_state::AgentStage;
    let mut target = workspace("w1", 1, "fix", 0);
    target.space.space_state.agent = AgentStage::Stopped { cause: None };
    let mut model = model_with(vec![space(target)]);
    model.update(Msg::Resume("w1".into()));
    let id = model.writes().pending().next().unwrap().id;
    let accepted = Accepted {
        stopped_commands: (0..9)
            .map(|seconds| vec!["sleep".to_owned(), seconds.to_string()])
            .collect(),
        ..Accepted::default()
    };
    model.update(Msg::WriteAccepted { id, accepted });
    let shell = Shell {
        focus: Focus::Thread,
        ..Shell::default()
    };

    let shown = screen(&model, &shell, 80, 12);

    assert!(shown.contains("ctrl+y copy the commands"), "{shown}");
}

#[test]
fn a_narrow_terminal_shows_only_the_pane_with_the_keys() {
    let model = shown();
    let mut shell = Shell::default();
    let threads = screen(&model, &shell, 60, 20);
    assert!(
        threads.contains("Quay") && !threads.contains("NORMAL"),
        "{threads}"
    );
    shell.focus = Focus::Thread;
    let thread = screen(&model, &shell, 60, 20);
    assert!(
        thread.contains("NORMAL") && !thread.contains("Quay"),
        "{thread}"
    );
}

#[test]
fn a_fill_is_never_the_default_colour() {
    assert!(matches!(filled().band, Some(Color::Rgb(..))));
}

#[test]
fn every_panel_tab_draws_at_every_size() {
    use quay_core::messages::PanelTab;
    for tab in PanelTab::ALL {
        let mut model = shown();
        model.update(Msg::OpenPanel(tab));
        let shell = Shell {
            focus: Focus::Thread,
            palette: filled(),
            ..Shell::default()
        };
        for (columns, rows) in [(1, 1), (8, 3), (20, 6), (66, 30), (120, 40)] {
            screen(&model, &shell, columns, rows);
        }
    }
}

#[test]
fn a_panel_shows_in_the_thread_s_place_under_its_title() {
    let mut model = shown();
    model.update(Msg::OpenPanel(quay_core::messages::PanelTab::Pr));
    let shell = Shell {
        focus: Focus::Thread,
        ..Shell::default()
    };
    let panel = screen(&model, &shell, 80, 24);
    assert!(
        panel.contains("fix")
            && panel.contains("links no PR")
            && !panel.contains("Message the agent"),
        "{panel}"
    );
}

#[test]
fn the_open_items_draw_at_every_size() {
    use quay_core::fixtures::{NOW, REPOSITORY, open_item, open_items};
    let mut model = shown();
    let items = vec![open_item("issue", 3, "Old bug"), open_item("pr", 9, "Fix")];
    model.update(open_items(items, Some(NOW), Some("offline")));
    model.update(Msg::ShowItems(REPOSITORY.parse().unwrap()));
    let mut shell = Shell {
        focus: Focus::Thread,
        palette: filled(),
        ..Shell::default()
    };
    shell.items.cursor = 1;
    for (columns, rows) in [(1, 1), (8, 3), (20, 6), (66, 30), (120, 40)] {
        screen(&model, &shell, columns, rows);
    }
    let wide = screen(&model, &shell, 100, 30);
    assert!(
        wide.contains("#9 Fix") && wide.contains("offline"),
        "{wide}"
    );
}

#[test]
fn the_settings_show_each_setting_with_its_value() {
    let mut model = shown();
    model.update(Msg::OpenSettings);
    let shell = Shell {
        focus: Focus::Thread,
        palette: filled(),
        ..Shell::default()
    };
    for (columns, rows) in [(1, 1), (8, 3), (20, 6), (66, 30)] {
        screen(&model, &shell, columns, rows);
    }
    let settings = screen(&model, &shell, 100, 30);
    assert!(
        settings.contains("Show done threads") && settings.contains("off"),
        "{settings}"
    );
}

#[test]
fn a_request_without_a_thread_is_told_above_the_view_and_shows_over_it() {
    use quay_core::fixtures::{NOW, at, issue_proposal};
    let proposal = Record::Approval(Box::new(issue_proposal("w1", 1, 3)));
    let gone = space(workspace("w1", 1, "fix", 0));
    let mut model = model_with(vec![gone.clone(), proposal]);
    model.update(Msg::Records {
        source: quay_core::replica::Source::local(),
        update: shoal_protocol::subscriptions::Update::Removed(gone.key()),
        at: at(NOW),
    });
    let mut shell = Shell {
        focus: Focus::Thread,
        ..Shell::default()
    };
    let told = screen(&model, &shell, 100, 30);
    assert!(
        told.contains("A request waits without a thread") && !told.contains("Fix login"),
        "{told}"
    );
    shell.requests.open = true;
    for (columns, rows) in [(1, 1), (8, 3), (20, 6)] {
        screen(&model, &shell, columns, rows);
    }
    let over = screen(&model, &shell, 100, 30);
    assert!(over.contains("Fix login"), "{over}");
}

#[test]
fn a_session_held_from_its_end_tells_that_it_starts_earlier() {
    use quay_core::fixtures::{SESSION_FILE, followed_session, replied, session_end, session_page};
    let mut model = shown();
    let shell = Shell {
        focus: Focus::Thread,
        ..Shell::default()
    };
    model.update(followed_session("w1", "one"));
    model.update(Msg::SessionEvents {
        space: "w1".into(),
        events: session_end(vec![replied("end")]),
    });
    let held = screen(&model, &shell, 80, 24);
    assert!(held.contains("The session starts earlier"), "{held}");
    model.update(Msg::ReadEarlierSession("w1".into()));
    let reading = screen(&model, &shell, 80, 24);
    assert!(reading.contains("Reading earlier"), "{reading}");
    model.update(Msg::SessionPageRead {
        space: "w1".into(),
        file: SESSION_FILE.into(),
        result: Ok(Box::new(session_page(
            SESSION_FILE,
            0,
            vec![replied("start")],
        ))),
    });
    let whole = screen(&model, &shell, 80, 24);
    assert!(
        whole.contains("start") && !whole.contains("earlier"),
        "{whole}"
    );
}

#[test]
fn a_draft_shows_without_the_panel_that_is_open() {
    let mut model = shown();
    model.update(Msg::OpenPanel(quay_core::messages::PanelTab::Pr));
    model.update(Msg::NewThread(quay_core::fixtures::REPOSITORY.into()));
    let shell = Shell {
        focus: Focus::Thread,
        ..Shell::default()
    };
    let draft = screen(&model, &shell, 80, 24);
    assert!(
        draft.contains("New thread in") && !draft.contains("gt next tab"),
        "{draft}"
    );
}

#[test]
fn the_shortcuts_scroll_to_those_a_small_terminal_cuts_off() {
    let model = shown();
    let mut shell = Shell {
        focus: Focus::Thread,
        ..Shell::default()
    };
    shell.show_help();
    let start = screen(&model, &shell, 80, 24);
    assert!(
        start.contains("Thread, normal mode") && !start.contains("quit, as ctrl+c"),
        "{start}"
    );
    shell.help = Some(crate::shell::HelpState {
        scroll: usize::MAX,
        ..Default::default()
    });
    let end = screen(&model, &shell, 80, 24);
    assert!(
        end.contains("quit, as ctrl+c") && !end.contains("Thread, normal mode"),
        "{end}"
    );
}

#[test]
fn a_short_terminal_scrolls_what_a_removal_takes_before_it_offers_to_remove() {
    let mut model = shown();
    model.update(Msg::RemoveSpace("w1".into()));
    let mut removal = quay_core::fixtures::removal("w1");
    removal.losses = (1..=9).map(|loss| format!("Loss {loss}.")).collect();
    removal.changed_files = Vec::new();
    let result = Ok(Box::new(removal));
    model.update(Msg::RemovalChecked {
        space: "w1".into(),
        result,
    });
    let mut shell = Shell::default();

    let start = screen(&model, &shell, 80, 10);
    assert!(
        start.contains("Loss 1.") && !start.contains("Loss 9."),
        "{start}"
    );
    assert!(start.contains("scroll to the end"), "{start}");
    assert!(!start.contains("y removes"), "{start}");

    shell.removal.scroll = usize::MAX;
    let end = screen(&model, &shell, 80, 10);
    assert!(end.contains("Loss 9.") && !end.contains("Loss 1."), "{end}");
    assert!(end.contains("y removes"), "{end}");
}

#[test]
fn a_frame_s_sides_stay_beside_what_the_frame_holds() {
    let model = shown();
    let mut shell = Shell {
        focus: Focus::Thread,
        ..Shell::default()
    };
    shell.show_help();
    let shortcuts = screen(&model, &shell, 80, 24);
    let row = (shortcuts.lines())
        .find(|line| line.contains("scroll half a page"))
        .expect("the shortcuts show");
    assert_eq!(row.matches('│').count(), 2, "{shortcuts}");
}

#[test]
fn a_view_without_a_thread_names_the_keys_that_lead_to_one() {
    let model = model_with(vec![space(workspace("w1", 1, "fix", 0))]);
    let shell = Shell::default();
    for (columns, rows) in [(1, 1), (8, 3), (20, 6), (66, 30)] {
        screen(&model, &shell, columns, rows);
    }
    let home = screen(&model, &shell, 120, 30);
    assert!(
        home.contains("█▀█") && home.contains("n new thread"),
        "{home}"
    );
}

#[test]
fn the_alert_on_the_cursor_stays_within_what_shows() {
    use quay_core::fixtures::alert;
    let alerts =
        (1..=9).map(|seq| Record::Alert(alert(seq, "push_failed", &format!("alert {seq}"))));
    let model = model_with(alerts.collect());
    let mut shell = Shell::default();
    shell.alerts.open = true;
    let first = screen(&model, &shell, 80, 12);
    assert!(
        first.contains("9 unread alerts")
            && first.contains("alert 9")
            && !first.contains("alert 1"),
        "{first}"
    );
    shell.alerts.cursor = 8;
    let last = screen(&model, &shell, 80, 12);
    assert!(last.contains("▌ alert 1"), "{last}");
}

#[test]
fn the_alerts_leave_the_view_with_the_last_unread_one() {
    let mut shell = Shell::default();
    shell.alerts.open = true;
    let shown = screen(&model_with(Vec::new()), &shell, 80, 12);
    assert!(!shown.contains("unread alert"), "{shown}");
}
