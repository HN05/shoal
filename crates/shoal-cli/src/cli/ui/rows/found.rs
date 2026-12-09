//! How text shows the spaces an item or a resource finds: one line each,
//! which `shoal status` prints and the picker among them shows.
use crate::cli::{
    list_status::ListStatusStyle,
    output::{Palette, Style},
    ui::{self, Cell},
};
use shoal_protocol::model::FoundSpace;
use shoal_selectors::Selector;

/// A line for each of `spaces`: its number, name, machine, state, and what
/// the item is to its work.
pub fn found_lines(spaces: &[FoundSpace], palette: Palette) -> Vec<String> {
    let states = (spaces.iter()).map(state_cell).collect();
    lines(spaces, states, palette)
}

/// [`found_lines`] for a picker, which shows the reason its command refuses
/// a space in place of the space's state.
pub(in crate::cli::ui) fn judged_found_lines(
    spaces: &[(FoundSpace, Option<String>)],
    palette: Palette,
) -> Vec<String> {
    let states = (spaces.iter())
        .map(|(space, refusal)| match refusal {
            Some(refusal) => (refusal.clone(), Some(Style::Muted)),
            None => state_cell(space),
        })
        .collect();
    let spaces: Vec<FoundSpace> = spaces.iter().map(|(space, _)| space.clone()).collect();
    lines(&spaces, states, palette)
}

fn lines(spaces: &[FoundSpace], states: Vec<Cell>, palette: Palette) -> Vec<String> {
    let numbers = (spaces.iter())
        .map(|space| Selector::from(space.number).to_string().len())
        .max()
        .unwrap_or(0);
    let rows = (spaces.iter().zip(states))
        .map(|(space, state)| row(space, numbers, state))
        .collect();
    ui::aligned(rows, palette)
}

fn state_cell(space: &FoundSpace) -> Cell {
    (space.state.label().into(), Some(space.state.style()))
}

/// Its number right-aligned in `width` columns, as listings show it.
fn row(space: &FoundSpace, width: usize, state: Cell) -> [Cell; 5] {
    [
        (
            format!("{:>width$}", Selector::from(space.number)),
            Some(Style::Muted),
        ),
        (space.name.to_string(), None),
        (space.machine.clone(), Some(Style::Muted)),
        state,
        (
            (space.relation)
                .map(|relation| relation.as_str().to_owned())
                .unwrap_or_default(),
            None,
        ),
    ]
}

#[cfg(test)]
mod tests;
