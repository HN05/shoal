//! The commands, seed builds and CI jobs `shoal queue` lists as running,
//! with what admission reserves for each.
use shoal_protocol::model::RunningBuild;

use super::{Cell, SpaceNumbers, aligned, number_cell};
use crate::{
    cli::output::{Palette, Style},
    client::output::queue::{reservation_label, running_end_label},
};

/// `heading`, then a row for each of `running`, none where nothing runs.
pub fn running_build_lines(
    heading: String,
    running: &[&RunningBuild],
    numbers: &SpaceNumbers,
    palette: Palette,
) -> Vec<String> {
    if running.is_empty() {
        return Vec::new();
    }
    let cells = (running.iter()).map(|build| -> [Cell; 5] {
        let number = numbers.get(&build.space_id).copied();
        [
            number.map_or((String::new(), None), number_cell),
            (build.name.to_string(), Some(Style::Heading)),
            (
                build.runs.clone().unwrap_or_else(|| build.kind.to_string()),
                None,
            ),
            (running_end_label(build.end), None),
            (reservation_label(&build.reservation), None),
        ]
    });
    let rows = aligned(cells.collect(), palette);
    std::iter::once(heading).chain(rows).collect()
}

#[cfg(test)]
mod tests;
