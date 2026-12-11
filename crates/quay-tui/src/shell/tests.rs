use super::{HelpState, ItemsState, PanelState, Shell, ThreadState};
use crate::ui::{Drawn, ViewDrawn};

/// A shell that scrolled its thread and its panel and moved down its
/// items.
fn moved() -> Shell {
    Shell {
        thread: ThreadState {
            scroll: 5,
            ..ThreadState::default()
        },
        panel: PanelState {
            scroll: 7,
            cursor: 2,
            ..PanelState::default()
        },
        items: ItemsState {
            cursor: 3,
            ..ItemsState::default()
        },
        ..Shell::default()
    }
}

fn places(shell: &Shell) -> (usize, usize, usize, usize) {
    let (panel, items) = (&shell.panel, &shell.items);
    (
        shell.thread.scroll,
        panel.scroll,
        panel.cursor,
        items.cursor,
    )
}

fn fitted(view: Option<ViewDrawn>) -> Shell {
    let mut shell = moved();
    shell.fit(Drawn {
        view,
        ..Drawn::default()
    });
    shell
}

#[test]
fn a_frame_keeps_only_the_view_it_drew_within_what_it_showed() {
    let thread = fitted(Some(ViewDrawn::Thread { overflow: 2 }));
    assert_eq!(places(&thread), (2, 7, 2, 3));
    assert!(thread.thread.at_top);
    let panel = fitted(Some(ViewDrawn::Panel { first: 4, rows: 2 }));
    assert_eq!(places(&panel), (5, 4, 1, 3));
    let items = fitted(Some(ViewDrawn::Items { rows: 1 }));
    assert_eq!(places(&items), (5, 7, 2, 0));
}

#[test]
fn a_frame_that_drew_no_view_keeps_every_place() {
    assert_eq!(places(&fitted(None)), (5, 7, 2, 3));
}

#[test]
fn the_shortcuts_stay_within_what_the_frame_could_not_show() {
    let mut shell = Shell {
        help: Some(HelpState {
            scroll: usize::MAX,
            ..HelpState::default()
        }),
        ..Shell::default()
    };
    shell.fit(Drawn {
        help_hidden: Some(20),
        ..Drawn::default()
    });
    assert_eq!(shell.help.map(|help| help.scroll), Some(20));
}
