//! How text shows the spaces an item or a resource finds: one line each,
//! which `shoal status` prints and the picker among them shows.
use crate::cli::{
    list_status::ListStatusStyle,
    output::{Palette, Style},
    ui::{self, Cell},
};
use shoal_protocol::model::FoundSpace;

/// A line for each of `spaces`: its number, name, machine, state, and what
/// the item is to its work.
pub fn found_lines(spaces: &[FoundSpace], palette: Palette) -> Vec<String> {
    let numbers = (spaces.iter())
        .map(|space| space.number.to_string().len())
        .max()
        .unwrap_or(0);
    let rows = (spaces.iter()).map(|space| row(space, numbers)).collect();
    ui::aligned(rows, palette)
}

/// Its number right-aligned in `width` columns, as listings show it.
fn row(space: &FoundSpace, width: usize) -> [Cell; 5] {
    [
        (format!("{:>width$}", space.number), Some(Style::Muted)),
        (space.name.to_string(), None),
        (space.machine.clone(), Some(Style::Muted)),
        (space.state.label().into(), Some(space.state.style())),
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
