use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use quay_core::{
    Msg,
    effects::TerminalTarget,
    messages::PanelTab,
    views::{
        Action, Role,
        thread::{ApprovalCard, QuestionCard, ThreadView},
    },
};

use super::{
    HALF_PAGE_LINES, Outcome, WHEEL_LINES,
    typing::{self, Typed},
};
use crate::{
    pane::{self, AgentControl, BottomPane},
    shell::{Mode, Shell, Tab, ThreadState},
};

/// What `key` does in the thread `view`.
pub fn key(shell: &mut Shell, view: &ThreadView, key: KeyEvent) -> Outcome {
    let scrolled_from = shell.thread.scroll;
    let outcome = match thread_chord(shell, view, key) {
        Some(outcome) => outcome,
        None => match pane::mode(view, &shell.thread) {
            Mode::Insert => insert_key(shell, view, key),
            Mode::Normal => {
                leave_insert(&mut shell.thread);
                normal_key(shell, view, key)
            }
        },
    };
    match (outcome, earlier_read(&shell.thread, view, scrolled_from)) {
        (Outcome::Send(mut msgs), Some(read)) => {
            msgs.push(read);
            Outcome::Send(msgs)
        }
        (outcome, _) => outcome,
    }
}

/// Scroll the thread `view` by a turn of the wheel, `up` or down.
pub fn wheel(shell: &mut Shell, view: &ThreadView, up: bool) -> Outcome {
    let state = &mut shell.thread;
    let scrolled_from = state.scroll;
    state.scroll = match up {
        true => state.scroll.saturating_add(WHEEL_LINES),
        false => state.scroll.saturating_sub(WHEEL_LINES),
    };
    let read = earlier_read(state, view, scrolled_from);
    Outcome::Send(read.into_iter().collect())
}

/// What reads more of the start of the agent's session: the user scrolled
/// up from `scrolled_from` at the top of what the timeline holds of it.
fn earlier_read(state: &ThreadState, view: &ThreadView, scrolled_from: usize) -> Option<Msg> {
    let up_from_top = state.at_top && state.scroll > scrolled_from;
    let earlier = view.earlier.as_ref().filter(|earlier| !earlier.reading)?;
    (up_from_top && pane::shown_tab(view, state) == Tab::Session).then(|| earlier.read.clone())
}

/// What a key does in a thread in either mode, if it is such a key.
fn thread_chord(shell: &mut Shell, view: &ThreadView, key: KeyEvent) -> Option<Outcome> {
    let state = &mut shell.thread;
    match key.code {
        KeyCode::PageUp => state.scroll += 2 * HALF_PAGE_LINES,
        KeyCode::PageDown => state.scroll = state.scroll.saturating_sub(2 * HALF_PAGE_LINES),
        KeyCode::Char('t') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            state.plan_open = !state.plan_open;
        }
        KeyCode::BackTab => state.show(pane::tab_after(view, state, 1)),
        _ => return None,
    }
    Some(Outcome::none())
}

/// Type into the field, or leave it for normal mode.
fn insert_key(shell: &mut Shell, view: &ThreadView, key: KeyEvent) -> Outcome {
    let typed = Typed::in_thread(&shell.thread, view);
    match (key.code, typed) {
        (KeyCode::Esc, _) | (_, None) => {
            leave_insert(&mut shell.thread);
            Outcome::none()
        }
        (_, Some(typed)) => typing::key(shell, &typed, key, true),
    }
}

fn leave_insert(state: &mut ThreadState) {
    state.mode = Mode::Normal;
    state.composing = false;
}

/// Move about the thread: an approval that waits takes the keys that
/// decide it, a question's picks those that choose among them, and the
/// rest go to the thread.
fn normal_key(shell: &mut Shell, view: &ThreadView, key: KeyEvent) -> Outcome {
    let pending_g = std::mem::take(&mut shell.thread.pending_g);
    match BottomPane::of(view, &shell.thread) {
        BottomPane::Approval(card) if decides(key) => return approval_key(shell, card, key),
        BottomPane::Picks(card) if chooses(key) => return pick_key(shell, card, key),
        _ => {}
    }
    if let Some(control) = agent_control(view, key) {
        return Outcome::one(control.msg.clone());
    }
    let control = key.modifiers.contains(KeyModifiers::CONTROL);
    let state = &mut shell.thread;
    match key.code {
        KeyCode::Char('d') if control => {
            state.scroll = state.scroll.saturating_sub(HALF_PAGE_LINES);
        }
        KeyCode::Char('u') if control => state.scroll += HALF_PAGE_LINES,
        KeyCode::Char('c') if control => return Outcome::Quit,
        KeyCode::Char(_) if control => {}
        KeyCode::Char('j') | KeyCode::Down => state.scroll = state.scroll.saturating_sub(1),
        KeyCode::Char('k') | KeyCode::Up => state.scroll += 1,
        KeyCode::Char('g') if pending_g => state.scroll = usize::MAX,
        KeyCode::Char('t') if pending_g => state.show(pane::tab_after(view, state, 1)),
        KeyCode::Char('T') if pending_g => state.show(pane::tab_after(view, state, -1)),
        KeyCode::Char('g') => state.pending_g = true,
        KeyCode::Char('G') => state.scroll = 0,
        KeyCode::Char('i' | 'a') | KeyCode::Enter => write(state),
        KeyCode::Esc => state.show(Tab::Session),
        KeyCode::Char('h') | KeyCode::Left | KeyCode::Tab => shell.enter_sidebar(),
        KeyCode::Char('/') => {
            shell.enter_sidebar();
            shell.sidebar.filtering = true;
        }
        KeyCode::Char('?') => shell.show_help(),
        KeyCode::Char(':') => return Outcome::one(Msg::OpenPalette),
        KeyCode::Char('d') => return Outcome::one(Msg::OpenPanel(PanelTab::Diff)),
        KeyCode::Char('p') => return Outcome::one(Msg::OpenPanel(PanelTab::Pr)),
        KeyCode::Char('t') => return Outcome::one(Msg::OpenTerminal(agent_terminal(view))),
        KeyCode::Char('D') => return Outcome::Send(removal(view).into_iter().collect()),
        KeyCode::Char('q') => return Outcome::Quit,
        _ => {}
    }
    Outcome::none()
}

/// What interrupts or resumes the agent of `view`, if `key` is the key
/// that does.
fn agent_control(view: &ThreadView, key: KeyEvent) -> Option<&Action> {
    let (control, action) = AgentControl::of(view)?;
    let KeyCode::Char(pressed) = key.code else {
        return None;
    };
    (plain(key) && control.hint().0.chars().eq([pressed])).then_some(action)
}

/// What asks to remove the space `view` shows, where it offers that.
fn removal(view: &ThreadView) -> Option<Msg> {
    (view.header.actions.iter())
        .find(|action| matches!(action.msg, Msg::RemoveSpace(_)))
        .map(|action| action.msg.clone())
}

/// The terminal of the agent of the space `view` shows.
fn agent_terminal(view: &ThreadView) -> TerminalTarget {
    TerminalTarget::Agent {
        space: view.space.clone(),
    }
}

/// Whether `key` is one that decides an approval or chooses among its
/// options.
fn decides(key: KeyEvent) -> bool {
    chooses(key) || (plain(key) && matches!(key.code, KeyCode::Char('y' | 'n')))
}

/// Whether `key` is one that moves among options or chooses one.
fn chooses(key: KeyEvent) -> bool {
    let chooses = matches!(
        key.code,
        KeyCode::Up | KeyCode::Down | KeyCode::Enter | KeyCode::Char('j' | 'k' | '1'..='9')
    );
    plain(key) && chooses
}

fn plain(key: KeyEvent) -> bool {
    !key.modifiers.contains(KeyModifiers::CONTROL)
}

/// Start typing: into the field that shows, or into the one that takes the
/// place of an approval that waits or of a question's picks.
fn write(state: &mut ThreadState) {
    state.mode = Mode::Insert;
    state.composing = true;
    state.cursor = usize::MAX;
}

fn approval_key(shell: &mut Shell, card: &ApprovalCard, key: KeyEvent) -> Outcome {
    decide(&mut shell.thread.choice, card, key)
}

fn pick_key(shell: &mut Shell, card: &QuestionCard, key: KeyEvent) -> Outcome {
    let picks: Vec<&Action> = card.offered.iter().map(|offered| &offered.pick).collect();
    sent(chosen(&mut shell.thread.choice, &picks, key))
}

/// What `key` does to the request `card`, whose option at `choice` is
/// marked: it moves among the options, or chooses one.
pub fn decide(choice_shown: &mut usize, card: &ApprovalCard, key: KeyEvent) -> Outcome {
    let by_role = |destructive: bool| {
        (card.actions.iter()).find(|action| (action.role == Role::Destructive) == destructive)
    };
    let actions: Vec<&Action> = card.actions.iter().collect();
    sent(match key.code {
        KeyCode::Char('y') => by_role(false),
        KeyCode::Char('n') => by_role(true),
        _ => chosen(choice_shown, &actions, key),
    })
}

/// The one of `actions` that `key` chooses: the marked one, or the one a
/// digit numbers. A key that moves the mark among them chooses none.
fn chosen<'a>(
    choice_shown: &mut usize,
    actions: &[&'a Action],
    key: KeyEvent,
) -> Option<&'a Action> {
    let last = actions.len().checked_sub(1)?;
    let choice = (*choice_shown).min(last);
    match key.code {
        KeyCode::Up | KeyCode::Char('k') => {
            *choice_shown = choice.saturating_sub(1);
            None
        }
        KeyCode::Down | KeyCode::Char('j') => {
            *choice_shown = (choice + 1).min(last);
            None
        }
        KeyCode::Enter => actions.get(choice).copied(),
        KeyCode::Char(digit @ '1'..='9') => actions.get(digit as usize - '1' as usize).copied(),
        _ => None,
    }
}

fn sent(chosen: Option<&Action>) -> Outcome {
    Outcome::Send(
        chosen
            .map(|action| action.msg.clone())
            .into_iter()
            .collect(),
    )
}
