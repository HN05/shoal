//! What a space may lease, each on a line that starts with the path that
//! `acquire` takes.
use shoal_protocol::config::repo::Lifetime;
use shoal_protocol::containers::ContainerCatalog;
use shoal_protocol::resources::{ResourceConfig, ResourceStatus};
use shoal_protocol::secrets::CatalogSecret;
use shoal_protocol::sections::{Catalog, OfferedPool, PortChoices};
use shoal_protocol::sim::SimulatorCatalog;
use shoal_selectors::{LeaseKind, Selector};

use super::leases::{Row, aligned, reason};
use crate::cli::output::{Palette, Style};

pub(super) fn lines(catalog: &Catalog, space: Option<Selector>, palette: Palette) -> Vec<String> {
    let offers = Offers { space, palette };
    let mut rows = Vec::new();
    let mut notes = Vec::new();
    if let Some(ports) = &catalog.ports {
        rows.extend(offers.ports(ports));
        notes.push(format!(
            "automatic ports: {}-{}, conflicts: {}",
            ports.start, ports.end, ports.on_conflict
        ));
    }
    if let Some(simulators) = &catalog.simulators {
        rows.push(offers.simulators(simulators));
    }
    rows.extend((catalog.containers.iter()).filter_map(|catalog| offers.containers(catalog)));
    let locks = catalog.resources.iter().flatten();
    rows.extend(locks.map(|pool| offers.pool(LeaseKind::Resources, pool)));
    let repos = catalog.repos.iter().flatten();
    rows.extend(repos.map(|pool| offers.pool(LeaseKind::Repos, pool)));
    rows.extend((catalog.secrets.iter().flatten()).map(|secret| offers.secret(secret)));
    let mut lines = aligned(&rows, palette);
    lines.extend(
        notes
            .into_iter()
            .map(|note| palette.paint(Style::Muted, note)),
    );
    lines
}

struct Offers {
    space: Option<Selector>,
    palette: Palette,
}

impl Offers {
    fn path(&self, kind: LeaseKind, name: Option<&str>) -> String {
        let lease = match name {
            Some(name) => format!("{kind}/{name}"),
            None => kind.to_string(),
        };
        match self.space {
            Some(space) => format!("{space}/{lease}"),
            None => lease,
        }
    }

    fn ports<'a>(&'a self, ports: &'a PortChoices) -> impl Iterator<Item = Row> + 'a {
        ports.configured.iter().map(|(name, port)| {
            let number = port
                .port
                .map_or("automatic".to_owned(), |port| port.to_string());
            let conflicts = port
                .on_conflict
                .map(|policy| format!("conflicts: {policy}"));
            let approval = approval(port.requires_approval, port.approval_lifetime);
            Row {
                path: self.path(LeaseKind::Ports, Some(name)),
                details: [
                    Some(number),
                    port.env.clone(),
                    conflicts,
                    approval,
                    reason(&port.reason),
                ]
                .into_iter()
                .flatten()
                .collect(),
                below: Vec::new(),
            }
        })
    }

    fn simulators(&self, catalog: &SimulatorCatalog) -> Row {
        let policy = &catalog.policy;
        let mut below: Vec<String> = (policy.profiles.iter())
            .map(|(name, profile)| {
                let runtime = match profile.runtime.as_str() {
                    "" => "latest iOS",
                    runtime => runtime,
                };
                let chosen = if catalog.preferred.contains(name) {
                    "  preferred"
                } else if policy.default.as_deref() == Some(name) {
                    "  default"
                } else {
                    ""
                };
                format!("--profile {name}  {}  {runtime}{chosen}", profile.device)
            })
            .collect();
        if policy.allow_any {
            below.push("other devices allowed with a reason".to_owned());
        }
        match &catalog.inventory_error {
            Some(error) => below.push(self.warned(format!("installed runtimes not read: {error}"))),
            None => below.extend((catalog.runtimes.iter()).map(|runtime| {
                let state = match runtime.is_available {
                    true => "installed",
                    false => "unavailable",
                };
                format!("--runtime \"{}\"  {state}", runtime.name)
            })),
        }
        Row {
            path: self.path(LeaseKind::Sims, None),
            details: vec![format!(
                "at most {} booted, {} devices, idle ones deleted after {} seconds",
                policy.max_booted, policy.max_devices, policy.idle_seconds
            )],
            below,
        }
    }

    /// None without a Compose file.
    fn containers(&self, catalog: &ContainerCatalog) -> Option<Row> {
        let compose = catalog.compose.clone()?;
        let ports = match catalog.ports.as_slice() {
            [] => None,
            ports => Some(format!("ports: {}", ports.join(", "))),
        };
        let runtime = match (&catalog.unavailable, catalog.runtime) {
            (Some(error), _) => Some(self.warned(format!("runtime unavailable: {error}"))),
            (None, runtime) => runtime.map(|runtime| runtime.to_string()),
        };
        let start = Some(format!("starts on {}", catalog.start));
        Some(Row {
            path: self.path(LeaseKind::Containers, None),
            details: ([Some(compose), ports, start, runtime].into_iter())
                .flatten()
                .collect(),
            below: Vec::new(),
        })
    }

    fn pool(&self, kind: LeaseKind, offered: &OfferedPool) -> Row {
        let definition = &offered.pool.definition;
        let capacity = match &offered.usage {
            Some(usage) => format!("{} of {} available", usage.available, usage.capacity),
            None => format!("capacity {}", definition.capacity),
        };
        let stale = (offered.usage.iter()).any(|usage| !usage.configuration_matches);
        let stale = stale.then(|| self.warned("held under an earlier configuration".to_owned()));
        let known = [
            Some(capacity),
            Some(offered.pool.scope.to_string()),
            reason(&definition.reason),
            stale,
        ];
        Row {
            path: self.path(kind, Some(&offered.pool.name)),
            details: known.into_iter().flatten().collect(),
            below: (definition.resources.iter())
                .map(|(name, member)| {
                    let used = (offered.usage.iter())
                        .flat_map(|usage| &usage.resources)
                        .find(|used| used.name == *name);
                    describe_member(name, member, used)
                })
                .collect(),
        }
    }

    fn secret(&self, secret: &CatalogSecret) -> Row {
        let delivery = match secret.tools.as_slice() {
            [] => "agent environment".to_owned(),
            tools => format!("tools: {}", tools.join(", ")),
        };
        let approval = approval(secret.requires_approval, secret.approval_lifetime);
        Row {
            path: self.path(LeaseKind::Secrets, Some(&secret.name)),
            details: std::iter::once(delivery).chain(approval).collect(),
            below: Vec::new(),
        }
    }

    fn warned(&self, text: String) -> String {
        self.palette.paint(Style::Warning, text)
    }
}

fn describe_member(name: &str, member: &ResourceConfig, used: Option<&ResourceStatus>) -> String {
    let capacity = match used {
        Some(used) if used.readers > 0 || used.writers > 0 => format!(
            "{} of {} available, {} readers, {} writers",
            used.available, used.capacity, used.readers, used.writers
        ),
        Some(used) => format!("{} of {} available", used.available, used.capacity),
        None => format!("capacity {}", member.capacity),
    };
    let known = [
        Some(format!("--member {name}")),
        Some(member.kind.to_string()),
        Some(capacity),
        (member.repo.as_ref()).map(|repository| format!("repository {repository}")),
        approval(member.requires_approval, member.approval_lifetime),
        reason(&member.reason),
    ];
    let known: Vec<String> = known.into_iter().flatten().collect();
    known.join("  ")
}

fn approval(required: bool, lifetime: Lifetime) -> Option<String> {
    required.then(|| format!("needs approval ({lifetime})"))
}

#[cfg(test)]
mod tests;
