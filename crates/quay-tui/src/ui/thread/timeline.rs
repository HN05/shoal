mod work;

use quay_core::views::{
    status::Tone,
    thread::{Author, Content, Said, TimelineItem},
};
use ratatui::{
    style::Style,
    text::{Line, Span},
};

use crate::{
    markdown,
    shell::Tab,
    ui::{Look, markdown as rendered, text, theme},
};

/// What starts a line of the user's.
pub const PROMPT: &str = "› ";
/// What starts what an agent or Shoal said or did.
const BULLET: &str = "• ";
const HANGING: &str = "  ";
/// The most lines of the agent's thinking an item shows.
const THINKING_ROWS: usize = 3;
/// The most lines of a prompt an item shows.
const PROMPT_ROWS: usize = 12;

/// The lines of `item` at `columns`.
pub fn item_lines(item: &TimelineItem, tab: Tab, look: Look, columns: usize) -> Vec<Line<'static>> {
    match &item.content {
        Content::Said(said) => said_lines(said, tab, &item.time, look, columns),
        Content::Prompt(text) => prompt_lines(text, look, columns),
        Content::Reply(text) => {
            let bullet = [Span::raw(BULLET)];
            rendered::markdown_with(
                &markdown::parse(text),
                look.palette,
                columns,
                &bullet,
                &hanging(),
            )
        }
        Content::Thinking(text) => {
            let style = theme::dim().patch(theme::italic());
            let thought = [Span::styled(text.trim().to_owned(), style)];
            let bullet = [Span::styled(BULLET, theme::dim())];
            shorten(
                text::wrap(&thought, columns, &bullet, &hanging()),
                THINKING_ROWS,
            )
        }
        Content::Error(message) => {
            let mark = [Span::styled("✗ ", theme::tone_danger())];
            let message = [Span::styled(message.clone(), theme::tone(Tone::Danger))];
            text::wrap(&message, columns, &mark, &hanging())
        }
        Content::Work(work) => work::lines(work, look.tick, columns),
    }
}

fn hanging() -> [Span<'static>; 1] {
    [Span::raw(HANGING)]
}

/// What the agent was prompted with, as the user's own lines.
fn prompt_lines(prompt: &str, look: Look, columns: usize) -> Vec<Line<'static>> {
    let prompt = [Span::raw(prompt.trim().to_owned())];
    let room = columns.saturating_sub(theme::BLOCK_INDENT);
    let lines = shorten(text::wrap(&prompt, room, &[], &[]), PROMPT_ROWS);
    look.palette.block(lines, columns)
}

fn said_lines(said: &Said, tab: Tab, time: &str, look: Look, columns: usize) -> Vec<Line<'static>> {
    let mut lines = match &said.author {
        Author::User => {
            let style = match said.pending {
                true => theme::dim(),
                false => Style::new(),
            };
            let text = [Span::styled(said.text.clone(), style)];
            let room = columns.saturating_sub(theme::BLOCK_INDENT);
            look.palette
                .block(text::wrap(&text, room, &[], &[]), columns)
        }
        Author::Space(_) => {
            let bullet = [Span::styled(BULLET, theme::tone(Tone::Attention))];
            rendered::markdown_with(
                &markdown::parse(&said.text),
                look.palette,
                columns,
                &bullet,
                &hanging(),
            )
        }
        Author::Shoal => {
            let bullet = [Span::styled(BULLET, theme::dim())];
            let text = [Span::styled(said.text.clone(), theme::dim())];
            text::wrap(&text, columns, &bullet, &hanging())
        }
    };
    lines.push(note(said, tab, time, columns));
    lines
}

/// The line under what was said that tells who said it, where and when.
fn note(said: &Said, tab: Tab, time: &str, columns: usize) -> Line<'static> {
    let author = match &said.author {
        Author::Space(name) => Some(name.clone()),
        Author::Shoal => Some("Shoal".to_owned()),
        Author::User => None,
    };
    let time = match said.pending {
        true => "sending".to_owned(),
        false => time.to_owned(),
    };
    // A thread's own tab already names it.
    let context = said.context.clone().filter(|_| tab == Tab::Session);
    let parts: Vec<_> = [author, context, Some(time)]
        .into_iter()
        .flatten()
        .collect();
    let note = text::truncate(&parts.join(" · "), columns.saturating_sub(HANGING.len()));
    Line::from(vec![Span::raw(HANGING), Span::styled(note, theme::dim())])
}

/// `lines` cut to `rows`, with how many lines that leaves out.
fn shorten(mut lines: Vec<Line<'static>>, rows: usize) -> Vec<Line<'static>> {
    let hidden = lines.len().saturating_sub(rows);
    if hidden > 0 {
        lines.truncate(rows);
        lines.push(Line::styled(
            format!("{HANGING}… +{hidden} lines"),
            theme::dim(),
        ));
    }
    lines
}
