//! The command palette: commands and threads, filtered by what the user
//! types and ranked by how well each matches.
use std::cmp::Reverse;

use super::{
    Action,
    sidebar::{branch, title},
    status::last_activity,
};
use crate::{Model, Msg, effects::TerminalTarget, messages::PanelTab};

/// The most threads the palette lists.
const MAX_THREADS: usize = 50;

#[derive(Debug, Clone)]
pub struct Palette {
    pub query: String,
    pub groups: Vec<PaletteGroup>,
}

#[derive(Debug, Clone)]
pub struct PaletteGroup {
    pub title: &'static str,
    pub items: Vec<PaletteItem>,
}

#[derive(Debug, Clone)]
pub struct PaletteItem {
    pub group: Group,
    pub title: String,
    pub subtitle: Option<String>,
    pub selected: bool,
    pub action: Action,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    Commands,
    Threads,
}

impl Group {
    fn title(self) -> &'static str {
        match self {
            Self::Commands => "Commands",
            Self::Threads => "Threads",
        }
    }
}

pub(crate) fn palette(model: &Model) -> Option<Palette> {
    let state = model.ui.palette.as_ref()?;
    let mut groups: Vec<PaletteGroup> = Vec::new();
    for item in items(model) {
        match groups.last_mut() {
            Some(group) if group.title == item.group.title() => group.items.push(item),
            _ => groups.push(PaletteGroup {
                title: item.group.title(),
                items: vec![item],
            }),
        }
    }
    Some(Palette {
        query: state.query.clone(),
        groups,
    })
}

/// The items the query matches, in the order the palette shows them, with
/// the selected one marked.
pub(crate) fn items(model: &Model) -> Vec<PaletteItem> {
    let Some(state) = &model.ui.palette else {
        return Vec::new();
    };
    let query = state.query.trim().to_lowercase();
    let mut scored: Vec<(i64, PaletteItem)> = candidates(model)
        .into_iter()
        .filter_map(|item| {
            let text = format!("{} {}", item.title, item.subtitle.as_deref().unwrap_or(""));
            score(&query, &text.to_lowercase()).map(|score| (score, item))
        })
        .collect();
    // Stable, so equal scores keep the candidates' own order.
    scored.sort_by_key(|(score, item)| (item.group, Reverse(*score)));
    let mut threads = 0;
    let mut shown: Vec<PaletteItem> = Vec::new();
    for (_, item) in scored {
        if item.group == Group::Threads {
            threads += 1;
            if threads > MAX_THREADS {
                continue;
            }
        }
        shown.push(item);
    }
    let selected = state.selected.min(shown.len().saturating_sub(1));
    if let Some(item) = shown.get_mut(selected) {
        item.selected = true;
    }
    shown
}

fn candidates(model: &Model) -> Vec<PaletteItem> {
    let command = |title: String, msg: Msg| PaletteItem {
        group: Group::Commands,
        action: Action::new(title.clone(), msg),
        title,
        subtitle: None,
        selected: false,
    };
    let mut items: Vec<PaletteItem> = (model.replica.repositories())
        .map(|repository| {
            let title = format!("New thread in {}", repository.display_name());
            command(title, Msg::NewThread(repository.id.clone()))
        })
        .collect();
    if let Some(space) = model.ui.selected_space() {
        let terminal = TerminalTarget::Agent {
            space: space.clone(),
        };
        items.push(command(
            "Open terminal".to_owned(),
            Msg::OpenTerminal(terminal),
        ));
        for tab in PanelTab::ALL {
            items.push(command(
                format!("Show {}", tab.label()),
                Msg::OpenPanel(tab),
            ));
        }
    }
    items.push(command("Settings".to_owned(), Msg::OpenSettings));
    let mut spaces: Vec<_> = model.replica.spaces().collect();
    spaces.sort_by_key(|record| Reverse(last_activity(record)));
    items.extend(spaces.into_iter().map(|record| PaletteItem {
        group: Group::Threads,
        title: format!("#{} {}", record.space.number.get(), title(model, record)),
        subtitle: branch(record),
        selected: false,
        action: Action::new("Open", Msg::SelectSpace(record.space.id.clone())),
    }));
    items
}

/// How well `query` matches `text`, both in lower case, or none when its
/// characters do not all appear in order. Consecutive characters and a
/// match at a word's start score higher; an empty query matches all alike.
pub(crate) fn score(query: &str, text: &str) -> Option<i64> {
    let mut score = 0;
    // Where the previous match ended, which a consecutive one starts at.
    let mut previous_end: Option<usize> = None;
    let mut rest = text.char_indices();
    for wanted in query.chars().filter(|c| !c.is_whitespace()) {
        let (index, found) = rest.find(|(_, c)| *c == wanted)?;
        score += 1;
        if previous_end == Some(index) {
            score += 4;
        }
        if !text[..index].ends_with(char::is_alphanumeric) {
            score += 3;
        }
        previous_end = Some(index + found.len_utf8());
    }
    Some(score)
}

#[cfg(test)]
mod tests;
