//! Each lease on a line that starts with the path that names it.
use shoal_protocol::containers::ContainerService;
use shoal_protocol::sections::{Lease, LeasedContainers, Leases, MachineLeases};
use shoal_protocol::sim::Simulator;
use shoal_selectors::Selector;

use crate::cli::output::{Palette, Style};

pub(super) fn lines(leases: &Leases, space: Option<Selector>, palette: Palette) -> Vec<String> {
    let rows: Vec<Row> = (leases.each())
        .map(|lease| Row::of(lease, space, palette))
        .collect();
    aligned(&rows, palette)
}

/// The leases of every space in one table, then the simulators no space
/// leases.
pub(super) fn machine_lines(leases: &MachineLeases, palette: Palette) -> Vec<String> {
    let rows: Vec<Row> = (leases.spaces.iter())
        .flat_map(|held| {
            let row = move |lease| Row::of(lease, Some(held.space), palette);
            held.leases.each().map(row)
        })
        .collect();
    let mut lines = aligned(&rows, palette);
    lines.extend((leases.unleased_simulators.iter()).map(|sim| {
        let details = simulator(sim).join("  ");
        palette.paint(Style::Muted, format!("not leased: {details}"))
    }));
    lines
}

/// A path a command takes, then what it names.
pub(super) struct Row {
    pub path: String,
    pub details: Vec<String>,
    /// The lines below it, such as a project's services.
    pub below: Vec<String>,
}

pub(super) fn aligned(rows: &[Row], palette: Palette) -> Vec<String> {
    let width = (rows.iter())
        .map(|row| shoal_text::width(&row.path))
        .max()
        .unwrap_or(0);
    (rows.iter())
        .flat_map(|row| {
            let path = palette.paint(Style::Heading, shoal_text::pad(&row.path, width));
            let line = format!("{path}  {}", row.details.join("  "));
            let below = row.below.iter().map(|line| format!("  {line}"));
            std::iter::once(line.trim_end().to_owned()).chain(below)
        })
        .collect()
}

impl Row {
    fn of(lease: Lease<'_>, space: Option<Selector>, palette: Palette) -> Self {
        let path = match space {
            Some(space) => format!("{space}/{}", lease.path()),
            None => lease.path(),
        };
        let mut below = Vec::new();
        let details = match lease {
            Lease::Port(port) => (vec![port.port.to_string(), port.env_var.clone()].into_iter())
                .chain(reason(&port.reason))
                .collect(),
            Lease::Simulator(sim) => simulator(sim),
            Lease::Containers(held) => {
                below = services(held, palette);
                containers(held, palette)
            }
            Lease::Resource(lease) => {
                let place = match &lease.repository {
                    Some(repository) => repository.path.display().to_string(),
                    None => lease.resource.clone(),
                };
                let acquirer = format!("acquired by {}", lease.acquirer.kind());
                (vec![place, lease.mode.to_string(), acquirer].into_iter())
                    .chain(reason(&lease.reason))
                    .collect()
            }
            Lease::Request(asked) => vec![
                palette.paint(
                    Style::Warning,
                    format!("request {} {}", asked.request, asked.status),
                ),
                format!("({})", asked.reason),
            ],
        };
        Self {
            path,
            details,
            below,
        }
    }
}

pub(super) fn reason(reason: &Option<String>) -> Option<String> {
    reason.as_ref().map(|reason| format!("({reason})"))
}

fn simulator(sim: &Simulator) -> Vec<String> {
    let known = [
        Some(sim.device.clone()),
        Some(sim.runtime.clone()),
        Some(sim.state.to_string()),
        sim.udid.clone(),
        reason(&sim.reason),
        sim.error.clone(),
    ];
    known.into_iter().flatten().collect()
}

fn containers(held: &LeasedContainers, palette: Palette) -> Vec<String> {
    let project = &held.project;
    let warned = |error: &String| palette.paint(Style::Warning, error);
    let known = [
        Some(project.state.to_string()),
        Some(format!("{} with {}", project.compose, project.runtime)),
        reason(&project.reason),
        project.error.as_ref().map(warned),
    ];
    known.into_iter().flatten().collect()
}

fn services(held: &LeasedContainers, palette: Palette) -> Vec<String> {
    let listed = held.services.iter().flatten().map(service);
    let error = (held.services_error.iter())
        .map(|error| palette.paint(Style::Warning, format!("services not read: {error}")));
    listed.chain(error).collect()
}

fn service(service: &ContainerService) -> String {
    let ports: Vec<String> = (service.ports.iter())
        .map(|port| format!("{} -> {}/{}", port.published, port.target, port.protocol))
        .collect();
    format!(
        "{}  {}  {}",
        service.service,
        service.state,
        ports.join(", ")
    )
    .trim_end()
    .to_owned()
}

#[cfg(test)]
mod tests;
