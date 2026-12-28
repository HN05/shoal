//! The commands, seed builds and CI jobs `shoal queue` lists as running,
//! with what admission reserves for each.
use shoal_protocol::model::RunningBuild;

use super::{Cell, SpaceNumbers, aligned, number_cell};
use crate::{
    cli::output::{Palette, Style},
    client::output::queue::reservation_label,
};

/// A heading, then a row for each of `running`, none where nothing runs.
pub fn running_build_lines(
    running: &[RunningBuild],
    numbers: &SpaceNumbers,
    palette: Palette,
) -> Vec<String> {
    if running.is_empty() {
        return Vec::new();
    }
    let cells = (running.iter()).map(|build| -> [Cell; 4] {
        let number = numbers.get(&build.space_id).copied();
        let reservation = reservation_label(&build.reservation);
        let detail = if build.has_process {
            reservation
        } else {
            format!("no process, {reservation}")
        };
        [
            number.map_or((String::new(), None), number_cell),
            (build.name.to_string(), Some(Style::Heading)),
            (
                build.runs.clone().unwrap_or_else(|| build.kind.to_string()),
                None,
            ),
            (detail, None),
        ]
    });
    let rows = aligned(cells.collect(), palette);
    std::iter::once("Running".to_owned()).chain(rows).collect()
}

#[cfg(test)]
mod tests;
