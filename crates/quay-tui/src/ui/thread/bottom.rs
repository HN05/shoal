use quay_core::views::{
    status::Tone,
    thread::{ApprovalCard, Composer, QuestionCard, ThreadView},
};
use ratatui::text::{Line, Span};

use super::{approval, header, picks, status, timeline::PROMPT};
use crate::{
    pane::{self, AgentControl, BottomPane},
    shell::{Mode, ThreadState},
    ui::{
        Look,
        field::{FieldView, field},
        footer, text, theme,
    },
};

/// The keys a thread's footer names in normal mode.
const NORMAL_HINTS: &[Hint] = &[
    ("i", "write"),
    ("j k", "scroll"),
    ("gt", "next tab"),
    ("d", "diff"),
    ("t", "terminal"),
    ("?", "shortcuts"),
];
/// The most lines the field the user types in grows to.
const FIELD_ROWS: usize = 8;
/// The gap and the footer under what a pane offers.
const ROWS_UNDER_OFFER: usize = 2;
const INDENT: &str = "  ";

/// The bottom of a thread: its lines, and where the cursor is among them
/// while the user types.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Pane {
    pub lines: Vec<Line<'static>>,
    pub cursor: Option<(usize, usize)>,
    /// The line that shows even where that costs the pane its last lines:
    /// the pick that enter takes.
    pub kept: Option<usize>,
}

impl Pane {
    fn push(&mut self, line: Line<'static>) {
        self.lines.push(line);
    }

    fn gap(&mut self) {
        self.lines.push(Line::default());
    }

    /// Add the block the user types in: the field, then `meta`, which
    /// tells whom it writes to.
    fn typing_block(&mut self, view: FieldView, meta: Line<'static>, look: Look, columns: usize) {
        let row = self.lines.len() + theme::BLOCK_EDGE + view.cursor.0;
        self.cursor = look
            .typing
            .then_some((row, theme::BLOCK_INDENT + view.cursor.1));
        let mut lines = view.lines;
        lines.extend([Line::default(), meta]);
        (self.lines).extend(look.palette.block(lines, columns));
    }
}

/// A key a footer names, before what it does.
type Hint = (&'static str, &'static str);
type Hints = Vec<Hint>;

/// What the agent does, then the request that waits or the field the user
/// types in, then the footer. `rows` is how many lines the terminal has
/// for them.
pub fn pane(
    view: &ThreadView,
    state: &ThreadState,
    look: Look,
    columns: usize,
    rows: usize,
) -> Pane {
    let mut pane = Pane::default();
    pane.status(view, state, look, columns);
    pane.gap();
    let hints = match BottomPane::of(view, state) {
        BottomPane::Composer(composer) => pane.composer(view, composer, state, look, columns),
        BottomPane::Approval(card) => pane.approval(card, state.choice, look, columns),
        BottomPane::Picks(card) => pane.picks(card, state.choice, columns, rows),
        BottomPane::Question(card) => pane.question(card, state, look, columns),
        BottomPane::Quiet(tab) => pane.quiet(tab.resolved),
    };
    let mode = pane::mode(view, state);
    pane.push(footer(mode, &hints, &place(view), look, columns));
    pane
}

impl Pane {
    /// What the agent does, and why the record of it may be out of date.
    fn status(&mut self, view: &ThreadView, state: &ThreadState, look: Look, columns: usize) {
        let (header, plan) = (&view.header, view.plan.as_ref());
        (self.lines).extend(status::lines(
            header,
            plan,
            state.plan_open,
            look.tick,
            columns,
        ));
        if let Some(stale) = &view.stale {
            self.push(Line::styled(
                format!("{INDENT}{stale}"),
                theme::tone(Tone::Attention),
            ));
        }
    }

    /// The field that writes to the agent, under the approval that waits
    /// meanwhile.
    fn composer(
        &mut self,
        view: &ThreadView,
        composer: &Composer,
        state: &ThreadState,
        look: Look,
        columns: usize,
    ) -> Hints {
        if pane::approval(view).is_some() {
            let note = format!("{INDENT}An approval waits for you · esc to decide");
            self.push(Line::styled(note, theme::tone(Tone::Attention)));
            self.gap();
        }
        let typed = compose(composer, state, columns);
        self.typing_block(typed, agent(view), look, columns);
        if let Some(hint) = &composer.hint {
            self.push(Line::styled(format!("{INDENT}{hint}"), theme::dim()));
        }
        match state.mode {
            Mode::Normal => normal_hints(view),
            Mode::Insert => vec![("enter", "send"), ("ctrl+j", "newline"), ("esc", "normal")],
        }
    }

    fn approval(
        &mut self,
        card: &ApprovalCard,
        choice: usize,
        look: Look,
        columns: usize,
    ) -> Hints {
        (self.lines).extend(approval::lines(card, choice, look.palette, columns));
        self.gap();
        vec![
            ("enter", "confirm"),
            ("j k", "choose"),
            ("i", "write a message"),
        ]
    }

    fn picks(&mut self, card: &QuestionCard, choice: usize, columns: usize, rows: usize) -> Hints {
        let rows = rows.saturating_sub(self.lines.len() + ROWS_UNDER_OFFER);
        let offer = picks::offer(card, choice, columns, rows);
        self.kept = Some(self.lines.len() + offer.marked);
        self.lines.extend(offer.lines);
        self.gap();
        vec![
            ("enter", "pick"),
            ("j k", "choose"),
            ("i", "write an answer"),
        ]
    }

    /// The answers on their way, then the field that answers the thread.
    fn question(
        &mut self,
        card: &QuestionCard,
        state: &ThreadState,
        look: Look,
        columns: usize,
    ) -> Hints {
        for sending in &card.sending {
            let sending = [Span::styled(format!("{sending} · sending"), theme::dim())];
            let prompt = [Span::styled(PROMPT, theme::dim())];
            (self.lines).extend(text::wrap(&sending, columns, &prompt, &indent()));
        }
        let notes = picks::notes(card, columns);
        if !notes.is_empty() {
            self.lines.extend(notes);
            self.gap();
        }
        let meta = Line::from(vec![
            Span::styled(card.number.clone(), theme::tone(Tone::Attention)),
            Span::styled(format!(" · {}", card.title), theme::dim()),
        ]);
        self.typing_block(question(card, state, columns), meta, look, columns);
        match state.mode {
            Mode::Normal => vec![("i", "answer"), ("gt", "next tab"), ("esc", "session")],
            Mode::Insert => vec![
                ("enter", "answer"),
                ("ctrl+j", "newline"),
                ("esc", "normal"),
            ],
        }
    }

    /// A thread that takes no answer, `resolved` or not.
    fn quiet(&mut self, resolved: bool) -> Hints {
        let note = match resolved {
            true => "This thread is resolved.",
            false => "This thread does not wait for you.",
        };
        self.push(Line::styled(format!("{INDENT}{note}"), theme::dim()));
        self.gap();
        vec![("gt", "next tab"), ("esc", "session")]
    }
}

/// The keys of normal mode, after the one that interrupts or resumes the
/// agent while the thread offers either.
fn normal_hints(view: &ThreadView) -> Hints {
    let control = AgentControl::of(view).map(|(control, _)| control.hint());
    (control.into_iter())
        .chain(NORMAL_HINTS.iter().copied())
        .collect()
}

/// Whom the composer writes to: the agent's tool, its mode and its model.
fn agent(view: &ThreadView) -> Line<'static> {
    let header = &view.header;
    let mut spans = Vec::new();
    if let Some(agent) = &header.agent {
        spans.push(Span::styled(agent.clone(), theme::accent()));
    }
    let model = view.usage.as_ref().and_then(|usage| usage.model.clone());
    for part in [header.mode.clone(), model].into_iter().flatten() {
        spans.push(Span::styled(format!(" · {part}"), theme::dim()));
    }
    Line::from(spans)
}

/// Where the agent works and how much its latest response read.
fn place(view: &ThreadView) -> String {
    let mut place: Vec<String> = header::branch(&view.toolbar).into_iter().collect();
    if let Some(usage) = &view.usage {
        place.push(format!("{} context", usage.context));
    }
    place.join(" · ")
}

/// The pane's last line, for the `mode` the keys are in.
fn footer(
    mode: Mode,
    hints: &[(&str, &str)],
    place: &str,
    look: Look,
    columns: usize,
) -> Line<'static> {
    let mode = match mode {
        Mode::Normal => footer::normal(look.palette),
        Mode::Insert => footer::insert(),
    };
    footer::line(mode, hints, place, columns)
}

fn compose(composer: &Composer, state: &ThreadState, columns: usize) -> FieldView {
    field(
        &composer.text,
        state.cursor,
        &composer.placeholder,
        &Span::raw(""),
        columns.saturating_sub(theme::BLOCK_INDENT),
        FIELD_ROWS,
    )
}

/// The field that answers a thread.
fn question(card: &QuestionCard, state: &ThreadState, columns: usize) -> FieldView {
    field(
        &card.answer,
        state.cursor,
        "Answer the agent",
        &Span::raw(""),
        columns.saturating_sub(theme::BLOCK_INDENT),
        FIELD_ROWS,
    )
}

fn indent() -> [Span<'static>; 1] {
    [Span::raw(INDENT)]
}
