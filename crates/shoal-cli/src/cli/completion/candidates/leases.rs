use anyhow::{Context as _, Result};
use clap_complete::engine::CompletionCandidate;

use super::super::{
    decorate::{LeaseAction, Target},
    typed::Typed,
};
use crate::client::{connection::CommandPaths, leases, overviews::SectionPart};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::reach::Question;
use shoal_protocol::sections::{Catalog, Content, Lease};
use shoal_protocol::sim::SimulatorCatalog;
use shoal_protocol::space_names::SpaceSelector;
use shoal_selectors::{LeaseKind, Section, Selector};

impl Typed {
    pub(super) async fn lease_names(
        &self,
        paths: &CommandPaths,
        workspace: &SpaceId,
        target: Target,
    ) -> Result<Vec<CompletionCandidate>> {
        let mut names = vec![];
        match target {
            Target::Members | Target::ResourceNames => {
                let overview = leases::resources(SpaceSelector::id(workspace))
                    .send(paths)
                    .await?;
                match target {
                    Target::Members => names.extend(
                        overview
                            .pools
                            .into_iter()
                            .filter(|p| Some(&p.name) == self.pool.as_ref())
                            .flat_map(|p| p.resources.into_iter().map(|r| r.name)),
                    ),
                    _ => names.extend(
                        overview
                            .leases
                            .into_iter()
                            .filter(|l| Some(&l.pool) == self.pool.as_ref())
                            .map(|l| l.name),
                    ),
                }
            }
            Target::Ports => {
                let catalog = leases::port_catalog(SpaceSelector::id(workspace))
                    .send(paths)
                    .await?;
                names.extend(catalog.configured.into_keys());
                let overview = leases::ports(SpaceSelector::id(workspace))
                    .send(paths)
                    .await?;
                names.extend(overview.reserved.into_iter().map(|p| p.name));
            }
            _ => unreachable!("{target:?} names no lease"),
        }
        Ok(names.into_iter().map(CompletionCandidate::new).collect())
    }

    /// The leases the space holds or requests that `current` may go on to
    /// name, and to acquire, those its config offers of the kind typed.
    pub(super) async fn lease_paths(
        &self,
        paths: &CommandPaths,
        action: LeaseAction,
        current: &str,
    ) -> Result<Vec<CompletionCandidate>> {
        let (space, path) = apart(current);
        let owner = match space.strip_suffix('/') {
            Some(space) => Selector::parse(space)?,
            None if self.daemon_resolves_target => return Ok(Vec::new()),
            None => {
                let spaces = crate::client::spaces::list(paths, Question::Read).await?;
                let acting = self.acting_space(self.workspace.as_ref(), &spaces);
                Selector::Space(acting.context("no current space")?.number)
            }
        };
        let read = async |section, entry: Option<String>| {
            let part = SectionPart {
                entry,
                ..SectionPart::default()
            };
            crate::client::overviews::section(paths, owner, section, None, None, part).await
        };
        let mut named = match read(Section::Leases, None).await? {
            Content::Leases(leases) => leases.each().map(Lease::path).collect(),
            _ => Vec::new(),
        };
        let kind = path.split_once('/').map(|(kind, _)| kind);
        // Any name fits a simulator's lease, and listing devices is slow.
        let offered = kind
            .and_then(Section::of_word)
            .and_then(LeaseKind::of)
            .filter(|kind| action == LeaseAction::Acquire && *kind != LeaseKind::Sims);
        if let Some(kind) = offered
            && let Content::Catalog(catalog) =
                read(Section::Catalog, Some(kind.to_string())).await?
        {
            named.extend(acquirable(&catalog, kind));
        }
        let candidate = |path: String| CompletionCandidate::new(format!("{space}{path}"));
        Ok(named.into_iter().map(candidate).collect())
    }
}

/// `current` as the space it starts with, up to its `/`, and the path of a
/// lease that follows.
fn apart(current: &str) -> (&str, &str) {
    let space = (current.split_once('/'))
        .filter(|(first, _)| Section::of_word(first).is_none())
        .map_or(0, |(first, _)| first.len() + 1);
    current.split_at(space)
}

/// The kinds of lease, after the space `current` names.
pub(in crate::cli::completion) fn kinds(current: &str) -> Vec<CompletionCandidate> {
    let (space, path) = apart(current);
    if path.contains('/') {
        return Vec::new();
    }
    let kind = |kind: LeaseKind| CompletionCandidate::new(format!("{space}{kind}"));
    LeaseKind::ALL.into_iter().map(kind).collect()
}

/// The paths of the leases of `kind` that `catalog` offers, without the
/// secrets that need no approval, which nobody acquires.
pub(in crate::cli::completion) fn acquirable(catalog: &Catalog, kind: LeaseKind) -> Vec<String> {
    let open = |name: &String| {
        let secrets = catalog.secrets.iter().flatten();
        (secrets.filter(|secret| !secret.requires_approval)).any(|secret| secret.name == *name)
    };
    (catalog.names().into_iter())
        .filter(|name| !open(name))
        .map(|name| format!("{kind}/{name}"))
        .collect()
}

pub(super) async fn simulator_inventory(
    paths: &CommandPaths,
    workspace: &SpaceId,
    target: Target,
) -> Result<Vec<CompletionCandidate>> {
    let catalog = leases::simulator_catalog(paths, SpaceSelector::id(workspace)).await?;
    Ok(match target {
        Target::SimulatorDevices => device_type_candidates(&catalog),
        _ => runtime_candidates(&catalog),
    })
}

/// Each available runtime by its identifier, which has no spaces for a
/// shell to quote, described by its name.
pub(in crate::cli::completion) fn runtime_candidates(
    catalog: &SimulatorCatalog,
) -> Vec<CompletionCandidate> {
    (catalog.runtimes.iter())
        .filter(|runtime| runtime.is_available)
        .map(|runtime| {
            CompletionCandidate::new(runtime.identifier.clone())
                .help(Some(runtime.name.clone().into()))
        })
        .collect()
}

pub(in crate::cli::completion) fn device_type_candidates(
    catalog: &SimulatorCatalog,
) -> Vec<CompletionCandidate> {
    (catalog.device_types.iter())
        .map(|device| {
            CompletionCandidate::new(device.identifier.clone())
                .help(Some(device.name.clone().into()))
        })
        .collect()
}
